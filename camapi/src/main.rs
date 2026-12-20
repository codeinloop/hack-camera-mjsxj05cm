//! camapi — API HTTP da câmera camcam (Xiaomi MJSXJ05CM, SigmaStar SSC323).
//!
//! Substitui o telnet para o app de gerenciamento. Toda rota, menos /v1/health, exige
//! `Authorization: Bearer <chave>`, com a chave lida de um arquivo na câmera.
//! Contrato em ../README.md.

mod auth;
mod clock;
mod cmd;
mod cpu;
mod night;
mod procs;
mod ptz;
mod status;

use std::io::{Cursor, Read};
use std::process::exit;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tiny_http::{Header, Method, Request, Response, Server};

use auth::ApiKey;
use clock::ClockSync;
use cpu::CpuSampler;
use night::NightMode;
use ptz::{Outcome, Ptz, PtzError};

/// Requisições atendidas ao mesmo tempo. O cliente é o backend do app; 4 sobra.
const WORKERS: usize = 4;
/// Espera antes de responder a uma chave errada (freia tentativa de adivinhar).
const BAD_KEY_DELAY: Duration = Duration::from_secs(1);
/// No máximo um aviso de chave inválida por intervalo (o log vai pro syslog, via perp).
const BAD_KEY_LOG_EVERY: Duration = Duration::from_secs(10);
/// Maior corpo de requisição aceito (os comandos têm poucas dezenas de bytes).
const MAX_BODY: u64 = 4096;
/// Rotas que existem (para responder 405, e não 404, quando o método está errado).
const ROUTES: [&str; 8] = [
    "/v1/status",
    "/v1/ptz",
    "/v1/ptz/move",
    "/v1/ptz/goto",
    "/v1/ptz/calibrate",
    "/v1/ptz/start",
    "/v1/night",
    "/v1/clock/sync",
];

/// (código HTTP, corpo JSON)
type Reply = (u16, Value);

struct Config {
    listen: String,
    key_file: String,
}

struct App {
    key: ApiKey,
    cpu: CpuSampler,
    ptz: Ptz,
    clock: Arc<ClockSync>,
    started: Instant,
    /// (último aviso no log, avisos omitidos desde então)
    bad_key_log: Mutex<(Option<Instant>, u64)>,
}

fn main() {
    let cfg = parse_args().unwrap_or_else(|e| fail(2, &e));
    let key = ApiKey::load(&cfg.key_file).unwrap_or_else(|e| fail(2, &e));
    let server = Server::http(&cfg.listen)
        .unwrap_or_else(|e| fail(1, &format!("nao abriu {}: {e}", cfg.listen)));
    let server = Arc::new(server);
    let app = Arc::new(App {
        key,
        cpu: CpuSampler::start(Duration::from_secs(5)),
        ptz: Ptz::new(),
        clock: Arc::new(ClockSync::new()),
        started: Instant::now(),
        bad_key_log: Mutex::new((None, 0)),
    });
    app.clock.start_daily();
    eprintln!(
        "camapi {} ouvindo em {}",
        env!("CARGO_PKG_VERSION"),
        cfg.listen
    );

    let mut workers = Vec::with_capacity(WORKERS);
    for i in 0..WORKERS {
        let (server, app) = (Arc::clone(&server), Arc::clone(&app));
        let spawned = thread::Builder::new()
            .name(format!("http{i}"))
            .stack_size(256 * 1024)
            .spawn(move || serve(&server, &app));
        match spawned {
            Ok(h) => workers.push(h),
            Err(e) => fail(1, &format!("nao criou a thread http{i}: {e}")),
        }
    }
    for w in workers {
        let _ = w.join();
    }
}

fn parse_args() -> Result<Config, String> {
    let mut cfg = Config {
        listen: "0.0.0.0:8080".into(),
        key_file: "/mnt/data/etc/camapi.key".into(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--listen" => cfg.listen = args.next().ok_or("--listen precisa de ENDERECO:PORTA")?,
            "--key-file" => cfg.key_file = args.next().ok_or("--key-file precisa de um caminho")?,
            "--version" => {
                println!("camapi {}", env!("CARGO_PKG_VERSION"));
                exit(0);
            }
            "-h" | "--help" => {
                println!(
                    "uso: camapi [--listen 0.0.0.0:8080] [--key-file /mnt/data/etc/camapi.key]"
                );
                exit(0);
            }
            other => return Err(format!("argumento desconhecido: {other} (veja --help)")),
        }
    }
    Ok(cfg)
}

fn fail(code: i32, msg: &str) -> ! {
    eprintln!("camapi: {msg}");
    exit(code)
}

fn serve(server: &Server, app: &App) {
    loop {
        match server.recv() {
            Ok(req) => handle(req, app),
            Err(e) => {
                eprintln!("camapi: erro recebendo requisicao: {e}");
                thread::sleep(Duration::from_millis(200));
            }
        }
    }
}

fn handle(mut req: Request, app: &App) {
    let path = req.url().split('?').next().unwrap_or_default().to_owned();
    let (code, body) = if path == "/v1/health" {
        (200, json!({ "ok": true }))
    } else if !app.key.accepts(header(&req, "Authorization")) {
        let from = req
            .remote_addr()
            .map_or_else(|| "?".into(), |a| a.to_string());
        log_bad_key(app, &from, &path);
        thread::sleep(BAD_KEY_DELAY);
        (401, error("unauthorized"))
    } else {
        match read_body(&mut req) {
            Ok(body) => route(req.method(), &path, &body, app),
            Err(reply) => reply,
        }
    };
    let _ = req.respond(json_response(code, &body));
}

fn log_bad_key(app: &App, from: &str, path: &str) {
    let Ok(mut log) = app.bad_key_log.lock() else {
        return;
    };
    let (last, omitted) = &mut *log;
    if last.is_some_and(|t| t.elapsed() < BAD_KEY_LOG_EVERY) {
        *omitted += 1;
        return;
    }
    let extra = match *omitted {
        0 => String::new(),
        n => format!(" (+{n} omitidas antes)"),
    };
    eprintln!("camapi: chave invalida de {from} em {path}{extra}");
    *last = Some(Instant::now());
    *omitted = 0;
}

fn route(method: &Method, path: &str, body: &[u8], app: &App) -> Reply {
    let result = match (method, path) {
        (Method::Get, "/v1/status") => Ok((
            200,
            status::collect(
                &app.cpu,
                app.started.elapsed().as_secs(),
                &app.ptz,
                &app.clock,
            ),
        )),
        (Method::Get, "/v1/ptz") => Ok((200, ptz_state_json(&app.ptz))),
        (Method::Post, "/v1/ptz/move") => ptz_move(body, app),
        (Method::Post, "/v1/ptz/goto") => ptz_goto(body, app),
        (Method::Post, "/v1/ptz/calibrate") => app
            .ptz
            .calibrate()
            .map(|()| (202, json!({ "calibrating": true, "eta_s": 35 })))
            .map_err(|e| ptz_error(&e)),
        (Method::Post, "/v1/ptz/start") => app
            .ptz
            .start()
            .map(|started| match started {
                true => (
                    202,
                    json!({ "started": true, "calibrating": true, "eta_s": 35 }),
                ),
                false => (200, json!({ "started": false, "running": true })),
            })
            .map_err(|e| ptz_error(&e)),
        (Method::Get, "/v1/night") => night::get()
            .map(|m| (200, json!({ "mode": m.name() })))
            .ok_or_else(|| (500, json!({ "error": "night_mode_unavailable" }))),
        (Method::Put, "/v1/night") => night_put(body),
        (Method::Post, "/v1/clock/sync") => clock_sync(body, app),
        (_, p) if ROUTES.contains(&p) => Err((405, error("method_not_allowed"))),
        _ => Err((404, error("not_found"))),
    };
    result.unwrap_or_else(|reply| reply)
}

// ---------- PTZ ----------

fn ptz_move(body: &[u8], app: &App) -> Result<Reply, Reply> {
    let req = json_body(body)?;
    let pan = int_field(&req, "pan", 2 * ptz::PAN_LIMIT)?;
    let tilt = int_field(&req, "tilt", 2 * ptz::TILT_LIMIT)?;
    if pan.is_none() && tilt.is_none() {
        return Err(bad_request(
            "informe pan e/ou tilt (unidades do motor, relativo)",
        ));
    }
    let out = app
        .ptz
        .move_by(pan.unwrap_or(0), tilt.unwrap_or(0))
        .map_err(|e| ptz_error(&e))?;
    Ok((200, outcome_json(&out)))
}

fn ptz_goto(body: &[u8], app: &App) -> Result<Reply, Reply> {
    let req = json_body(body)?;
    let h = int_field(&req, "h", 2 * ptz::PAN_LIMIT)?;
    let v = int_field(&req, "v", 2 * ptz::TILT_LIMIT)?;
    if h.is_none() && v.is_none() {
        return Err(bad_request(
            "informe h e/ou v (unidades do motor, centro 0 0)",
        ));
    }
    let out = app.ptz.goto(h, v).map_err(|e| ptz_error(&e))?;
    Ok((200, outcome_json(&out)))
}

fn ptz_state_json(ptz: &Ptz) -> Value {
    let s = ptz.state();
    json!({
        "motord": s.motord,
        "calibrating": s.calibrating,
        "h": s.position.map(|p| p.0),
        "v": s.position.map(|p| p.1),
        "limits": { "h": ptz::PAN_LIMIT, "v": ptz::TILT_LIMIT },
    })
}

fn outcome_json(o: &Outcome) -> Value {
    json!({
        "h": o.h,
        "v": o.v,
        "clamped": o.clamped,
        "confirmed": o.confirmed,
        "elapsed_ms": o.elapsed_ms,
    })
}

fn ptz_error(e: &PtzError) -> Reply {
    let (code, name) = e.http();
    match e.detail() {
        Some(detail) => (code, json!({ "error": name, "detail": detail })),
        None => (code, error(name)),
    }
}

// ---------- modo noturno e relógio ----------

fn night_put(body: &[u8]) -> Result<Reply, Reply> {
    let req = json_body(body)?;
    let mode = req
        .get("mode")
        .and_then(Value::as_str)
        .and_then(NightMode::from_name)
        .ok_or_else(|| bad_request("mode: \"auto\", \"day\" ou \"night\""))?;
    let now = night::set(mode)
        .map_err(|e| (500, json!({ "error": "night_mode_failed", "detail": e })))?;
    Ok((200, json!({ "mode": now.name() })))
}

fn clock_sync(body: &[u8], app: &App) -> Result<Reply, Reply> {
    let req = json_body(body)?;
    let report = match req.get("utc") {
        None | Some(Value::Null) => app.clock.sync_from_network(),
        Some(utc) => {
            let utc = utc
                .as_i64()
                .filter(|&t| clock::plausible_utc(t))
                .ok_or_else(|| {
                    bad_request("utc: segundos desde 1970 (inteiro, de 2025 em diante)")
                })?;
            app.clock.sync_from_utc(utc, "app")
        }
    }
    .map_err(|e| (502, json!({ "error": "clock_sync_failed", "detail": e })))?;
    Ok((
        200,
        json!({ "local": clock::now().text, "source": report.source, "adjust_s": report.adjust_s }),
    ))
}

// ---------- HTTP ----------

fn read_body(req: &mut Request) -> Result<Vec<u8>, Reply> {
    let mut body = Vec::new();
    req.as_reader()
        .take(MAX_BODY + 1)
        .read_to_end(&mut body)
        .map_err(|_| bad_request("nao deu para ler o corpo"))?;
    if body.len() as u64 > MAX_BODY {
        return Err((413, error("body_too_large")));
    }
    Ok(body)
}

/// Corpo vazio vira `null` (as rotas que aceitam corpo opcional tratam assim).
fn json_body(body: &[u8]) -> Result<Value, Reply> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(Value::Null);
    }
    serde_json::from_slice(body).map_err(|e| bad_request(&format!("JSON invalido: {e}")))
}

/// Campo inteiro opcional, com |valor| <= max_abs.
fn int_field(req: &Value, name: &str, max_abs: i32) -> Result<Option<i32>, Reply> {
    match req.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .filter(|n| n.abs() <= max_abs)
            .map(Some)
            .ok_or_else(|| bad_request(&format!("{name}: inteiro entre -{max_abs} e {max_abs}"))),
    }
}

fn header<'a>(req: &'a Request, name: &str) -> Option<&'a str> {
    req.headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

fn error(code: &str) -> Value {
    json!({ "error": code })
}

fn bad_request(detail: &str) -> Reply {
    (400, json!({ "error": "bad_request", "detail": detail }))
}

fn json_response(code: u16, body: &Value) -> Response<Cursor<Vec<u8>>> {
    let content_type = Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
        .expect("cabecalho fixo e valido");
    Response::from_data(body.to_string().into_bytes())
        .with_status_code(code)
        .with_header(content_type)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valida_campos_inteiros() {
        let v: Value = serde_json::from_str(r#"{"pan": -10, "tilt": 500, "x": "a"}"#).unwrap();
        assert_eq!(int_field(&v, "pan", 520).unwrap(), Some(-10));
        assert_eq!(int_field(&v, "nada", 520).unwrap(), None);
        assert_eq!(int_field(&v, "tilt", 90).unwrap_err().0, 400);
        assert_eq!(int_field(&v, "x", 90).unwrap_err().0, 400);
    }

    #[test]
    fn corpo_vazio_e_invalido() {
        assert_eq!(json_body(b"  \n").unwrap(), Value::Null);
        assert_eq!(json_body(b"{nao").unwrap_err().0, 400);
    }
}
