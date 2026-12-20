//! Relógio da câmera: hora de parede (a do OSD) e sincronização.
//!
//! O uClibc da câmera tem um fuso embutido errado, UTC-2 (e /etc/TZ está vazio). Para o OSD
//! mostrar a hora de São Paulo (UTC-3), o relógio do sistema fica em UTC - 1 h (medido:
//! câmera - PC = -3600 s). Este binário é musl e não aplica fuso nenhum, então faz a conta à mão.
//!
//! A câmera não tem NTP (a internet dela está bloqueada no roteador): a hora vem do header HTTP
//! `Date` do homelab ou do roteador, ou do próprio app (POST /v1/clock/sync com {"utc": ...}).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Fuso embutido no uClibc da câmera (UTC-2), em segundos.
const CAMERA_TZ_OFFSET_S: i64 = -2 * 3600;
/// Fuso de São Paulo (UTC-3, sem horário de verão).
const SAO_PAULO_OFFSET_S: i64 = -3 * 3600;
/// Antes disso o relógio não foi acertado (sem sync a câmera volta pra 1969/1970 no boot).
const MIN_VALID_YEAR: i64 = 2025;
/// Onde buscar a hora (header HTTP Date), na ordem: MediaMTX do homelab, roteador.
pub const HTTP_SOURCES: [&str; 2] = ["<HOMELAB_IP>:8889", "<GATEWAY>:80"];
const NET_TIMEOUT: Duration = Duration::from_secs(3);
const DAILY: Duration = Duration::from_secs(24 * 3600);
const RETRY: Duration = Duration::from_secs(5 * 60);
const FIRST_SYNC_DELAY: Duration = Duration::from_secs(30);

pub struct WallClock {
    pub text: String,
    pub synced: bool,
}

pub fn now() -> WallClock {
    wall_clock(system_epoch())
}

fn system_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn wall_clock(epoch: i64) -> WallClock {
    let local = epoch + CAMERA_TZ_OFFSET_S;
    let (days, secs) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(days);
    WallClock {
        text: format!(
            "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
            secs / 3600,
            secs % 3600 / 60,
            secs % 60
        ),
        synced: y >= MIN_VALID_YEAR,
    }
}

/// UTC real -> valor do relógio do sistema que faz o OSD mostrar a hora de São Paulo.
fn camera_epoch_for(utc: i64) -> i64 {
    utc + SAO_PAULO_OFFSET_S - CAMERA_TZ_OFFSET_S
}

/// Hora UTC aceitável para acertar o relógio (de 2025 em diante).
pub fn plausible_utc(utc: i64) -> bool {
    wall_clock(camera_epoch_for(utc)).synced
}

/// Dias desde 1970-01-01 -> (ano, mês, dia). Algoritmo de Howard Hinnant ("civil_from_days").
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[derive(Clone)]
pub struct SyncReport {
    pub source: String,
    /// Quanto o relógio andou no acerto (positivo = estava atrasado).
    pub adjust_s: i64,
    pub at: Instant,
}

/// Guarda o último acerto e faz o acerto diário em segundo plano.
pub struct ClockSync {
    last: Mutex<Option<SyncReport>>,
}

impl ClockSync {
    pub fn new() -> Self {
        Self {
            last: Mutex::new(None),
        }
    }

    pub fn last(&self) -> Option<SyncReport> {
        self.last.lock().ok()?.clone()
    }

    /// Acerta pela primeira fonte HTTP que responder.
    pub fn sync_from_network(&self) -> Result<SyncReport, String> {
        let mut errors = Vec::new();
        for source in HTTP_SOURCES {
            match http_date_utc(source) {
                Ok(utc) => return self.sync_from_utc(utc, source),
                Err(e) => errors.push(format!("{source}: {e}")),
            }
        }
        Err(errors.join("; "))
    }

    /// Acerta com uma hora UTC dada (ex.: mandada pelo app).
    pub fn sync_from_utc(&self, utc: i64, source: &str) -> Result<SyncReport, String> {
        let target = camera_epoch_for(utc);
        if !wall_clock(target).synced {
            return Err(format!("hora invalida: utc={utc}"));
        }
        let before = system_epoch();
        set_system_epoch(target)?;
        let report = SyncReport {
            source: source.to_owned(),
            adjust_s: target - before,
            at: Instant::now(),
        };
        if let Ok(mut last) = self.last.lock() {
            *last = Some(report.clone());
        }
        Ok(report)
    }

    /// 30 s depois de subir e depois uma vez por dia; se falhar, tenta de novo em 5 min.
    pub fn start_daily(self: &Arc<Self>) {
        let me = Arc::clone(self);
        let spawned = thread::Builder::new()
            .name("clock".into())
            .stack_size(128 * 1024)
            .spawn(move || {
                thread::sleep(FIRST_SYNC_DELAY);
                loop {
                    let wait = match me.sync_from_network() {
                        Ok(r) => {
                            eprintln!(
                                "camapi: relogio acertado por {} ({:+} s)",
                                r.source, r.adjust_s
                            );
                            DAILY
                        }
                        Err(e) => {
                            eprintln!("camapi: relogio nao acertado: {e}");
                            RETRY
                        }
                    };
                    thread::sleep(wait);
                }
            });
        if let Err(e) = spawned {
            eprintln!("camapi: sem acerto diario do relogio: {e}");
        }
    }
}

/// HEAD / no servidor e lê o header `Date` (RFC 7231, sempre em GMT).
fn http_date_utc(addr: &str) -> Result<i64, String> {
    let sock: SocketAddr = addr
        .parse()
        .map_err(|e| format!("endereco invalido: {e}"))?;
    let mut stream = TcpStream::connect_timeout(&sock, NET_TIMEOUT).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(NET_TIMEOUT))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(NET_TIMEOUT))
        .map_err(|e| e.to_string())?;
    let host = addr.split(':').next().unwrap_or(addr);
    write!(
        stream,
        "HEAD / HTTP/1.0\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .map_err(|e| e.to_string())?;
    let mut response = Vec::with_capacity(1024);
    // Só os headers interessam; para no fim da conexão, no prazo ou em 8 KB.
    let _ = stream.take(8192).read_to_end(&mut response);
    parse_date_header(&String::from_utf8_lossy(&response))
        .ok_or_else(|| "resposta sem header Date".into())
}

fn parse_date_header(response: &str) -> Option<i64> {
    let value = response.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("date")
            .then_some(value.trim())
    })?;
    let t = httpdate::parse_http_date(value).ok()?;
    Some(t.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64)
}

#[cfg(target_os = "linux")]
fn set_system_epoch(epoch: i64) -> Result<(), String> {
    // SAFETY: timespec zerado e preenchido aqui; clock_settime só lê o ponteiro durante a chamada.
    let r = unsafe {
        let mut ts: libc::timespec = std::mem::zeroed();
        ts.tv_sec = epoch as _;
        libc::clock_settime(libc::CLOCK_REALTIME, &ts)
    };
    if r == 0 {
        Ok(())
    } else {
        Err(format!(
            "clock_settime: {}",
            std::io::Error::last_os_error()
        ))
    }
}

#[cfg(not(target_os = "linux"))]
fn set_system_epoch(_epoch: i64) -> Result<(), String> {
    Err("acertar o relogio so funciona na camera".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mostra_a_mesma_hora_do_osd() {
        // `date` na câmera mostrou "Tue Dec  8 17:43:27 -02 2026" => epoch = 19:43:27 UTC.
        let c = wall_clock(1_796_759_007);
        assert_eq!(c.text, "2026-12-08 17:43:27");
        assert!(c.synced);
    }

    #[test]
    fn relogio_nao_acertado() {
        let c = wall_clock(0);
        assert_eq!(c.text, "1969-12-31 22:00:00");
        assert!(!c.synced);
    }

    #[test]
    fn utc_real_vira_hora_de_sao_paulo_no_osd() {
        // 20:43:27 UTC = 17:43:27 em São Paulo; o relógio da câmera fica 1 h atrás do UTC.
        let utc = 1_796_762_607;
        assert_eq!(camera_epoch_for(utc), utc - 3600);
        assert_eq!(
            wall_clock(camera_epoch_for(utc)).text,
            "2026-12-08 17:43:27"
        );
    }

    #[test]
    fn le_o_header_date() {
        let r = "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nDate: Tue, 08 Dec 2026 20:43:27 GMT\r\n\r\n";
        assert_eq!(parse_date_header(r), Some(1_796_762_607));
        assert_eq!(parse_date_header("HTTP/1.1 200 OK\r\n\r\n"), None);
    }
}
