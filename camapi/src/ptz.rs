//! PTZ pelo motord (o daemon do hack). Ele recebe comandos de texto em /var/run/event
//! ("pan forward N", "tilt reverse N", ...) e guarda a posição em /var/run/position ("H V",
//! centro = 0 0). Unidades do motor: pan ±260 (~0,69° cada), tilt ±45.
//!
//! Como o motord se comporta (medido na câmera em 2026-12-08):
//! - grava /var/run/status assim que aceita o comando, e /var/run/position só no FIM do movimento;
//! - num movimento que não faria nada (já no limite) ele não grava nada;
//! - se chegar um comando enquanto o motor ainda anda, o driver PWM reclama
//!   ("cannot enable/disable group 1 again") e o motord MORRE.
//!
//! Por isso a API calcula o alvo e aplica o limite ela mesma, manda ao motord só o delta exato
//! dentro do limite (todo comando enviado anda de verdade) e considera o movimento terminado
//! quando /var/run/position é regravado. Se o motord não confirmar no prazo, o próximo eixo não
//! é enviado. O `goto` do próprio motord (percentual, pan invertido, sem limite) não é usado.
//! Um comando por vez; o que chegar no meio recebe "ocupado".

use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use crate::{cmd, procs};

const EVENT: &str = "/var/run/event";
const POSITION: &str = "/var/run/position";
const MOTORD: &str = "/mnt/sdcard/hacks/motor-control/bin/motord";
pub const PAN_LIMIT: i32 = 260;
pub const TILT_LIMIT: i32 = 45;
/// Ao subir (e no comando calibrate) o motord varre até os batentes: ~35 s sem aceitar comando.
const CALIBRATION: Duration = Duration::from_secs(40);
/// Prazo para o motord terminar um movimento. Medido: ~21 ms por unidade; aqui o dobro + base.
const MOVE_BASE: Duration = Duration::from_millis(1000);
const MOVE_PER_UNIT: Duration = Duration::from_millis(45);
const POLL: Duration = Duration::from_millis(20);
/// Folga depois de o motord gravar a posição, antes de mandar o próximo comando.
const SETTLE: Duration = Duration::from_millis(50);

#[derive(Debug)]
pub enum PtzError {
    NotRunning,
    Missing,
    Busy,
    Calibrating,
    PositionUnknown,
    Io(String),
}

impl PtzError {
    /// (código HTTP, código de erro do contrato)
    pub fn http(&self) -> (u16, &'static str) {
        match self {
            Self::NotRunning => (503, "motord_not_running"),
            Self::Missing => (503, "motord_missing"),
            Self::Busy => (409, "ptz_busy"),
            Self::Calibrating => (409, "ptz_calibrating"),
            Self::PositionUnknown => (503, "position_unknown"),
            Self::Io(_) => (500, "io_error"),
        }
    }

    pub fn detail(&self) -> Option<&str> {
        match self {
            Self::Io(msg) => Some(msg),
            _ => None,
        }
    }
}

pub struct Outcome {
    pub h: i32,
    pub v: i32,
    /// O pedido passava do limite e foi cortado no limite.
    pub clamped: bool,
    /// O motord terminou (gravou a posição) dentro do prazo em todos os eixos.
    pub confirmed: bool,
    pub elapsed_ms: u64,
}

pub struct State {
    pub motord: bool,
    pub calibrating: bool,
    pub position: Option<(i32, i32)>,
}

pub struct Ptz {
    lock: Mutex<()>,
    motord: procs::PidCache,
    calibrate_started: Mutex<Option<Instant>>,
}

impl Ptz {
    pub fn new() -> Self {
        Self {
            lock: Mutex::new(()),
            motord: procs::PidCache::new("motord"),
            calibrate_started: Mutex::new(None),
        }
    }

    pub fn state(&self) -> State {
        let pid = self.motord.get();
        State {
            motord: pid.is_some(),
            calibrating: self.calibrating(pid),
            position: read_position(),
        }
    }

    /// Movimento relativo em unidades do motor; positivo = forward (H/V aumentam).
    pub fn move_by(&self, pan: i32, tilt: i32) -> Result<Outcome, PtzError> {
        let _one_at_a_time = self.lock.try_lock().map_err(|_| PtzError::Busy)?;
        self.ready()?;
        let (h, v) = read_position().ok_or(PtzError::PositionUnknown)?;
        go(h, v, h.saturating_add(pan), v.saturating_add(tilt))
    }

    /// Posição absoluta em unidades do motor (centro 0 0). Eixo omitido = fica onde está.
    pub fn goto(&self, h: Option<i32>, v: Option<i32>) -> Result<Outcome, PtzError> {
        let _one_at_a_time = self.lock.try_lock().map_err(|_| PtzError::Busy)?;
        self.ready()?;
        let (cur_h, cur_v) = read_position().ok_or(PtzError::PositionUnknown)?;
        go(cur_h, cur_v, h.unwrap_or(cur_h), v.unwrap_or(cur_v))
    }

    /// Dispara a calibração (varre até os batentes, ~35 s). Responde na hora.
    pub fn calibrate(&self) -> Result<(), PtzError> {
        let _one_at_a_time = self.lock.try_lock().map_err(|_| PtzError::Busy)?;
        self.ready()?;
        send_event("calibrate")?;
        if let Ok(mut started) = self.calibrate_started.lock() {
            *started = Some(Instant::now());
        }
        Ok(())
    }

    /// Sobe o motord se não estiver rodando. `Ok(true)` = subiu agora (e vai calibrar ~35 s).
    pub fn start(&self) -> Result<bool, PtzError> {
        let _one_at_a_time = self.lock.try_lock().map_err(|_| PtzError::Busy)?;
        if procs::find_pid("motord").is_some() {
            return Ok(false);
        }
        if !Path::new(MOTORD).exists() {
            return Err(PtzError::Missing);
        }
        // O motord observa o arquivo "event" da pasta atual, por isso o cd. O sh termina na hora e o
        // motord fica com o init: não vira processo filho (nem zumbi) da API. Sem pipe nenhum
        // (run_quiet): o sh do busybox guarda uma cópia do stdout ao redirecionar, e o motord
        // herdaria o pipe, travando quem estivesse lendo.
        let script = format!("cd /var/run && exec {MOTORD} </dev/null >/dev/null 2>&1 &");
        cmd::run_quiet("/bin/sh", &["-c", &script], Duration::from_secs(3))
            .filter(|&ok| ok)
            .ok_or_else(|| PtzError::Io("sh nao conseguiu iniciar o motord".into()))?;
        for _ in 0..50 {
            if procs::find_pid("motord").is_some() {
                return Ok(true);
            }
            thread::sleep(POLL);
        }
        Err(PtzError::Io("motord nao apareceu depois de iniciar".into()))
    }

    fn ready(&self) -> Result<(), PtzError> {
        let pid = self.motord.get().ok_or(PtzError::NotRunning)?;
        if self.calibrating(Some(pid)) {
            return Err(PtzError::Calibrating);
        }
        Ok(())
    }

    fn calibrating(&self, motord_pid: Option<u32>) -> bool {
        let by_command = self
            .calibrate_started
            .lock()
            .is_ok_and(|started| started.is_some_and(|t| t.elapsed() < CALIBRATION));
        let just_started = motord_pid
            .and_then(procs::age_s)
            .is_some_and(|age| age < CALIBRATION.as_secs_f64());
        by_command || just_started
    }
}

/// Leva de (cur_h, cur_v) até (want_h, want_v), cortando no limite. Pan primeiro, depois tilt;
/// se o pan não for confirmado, o tilt não é enviado (nunca dois comandos com o motor andando).
fn go(cur_h: i32, cur_v: i32, want_h: i32, want_v: i32) -> Result<Outcome, PtzError> {
    let to_h = want_h.clamp(-PAN_LIMIT, PAN_LIMIT);
    let to_v = want_v.clamp(-TILT_LIMIT, TILT_LIMIT);
    let started = Instant::now();
    let confirmed = step("pan", to_h - cur_h)? && step("tilt", to_v - cur_v)?;
    let (h, v) = read_position().ok_or(PtzError::PositionUnknown)?;
    Ok(Outcome {
        h,
        v,
        clamped: (to_h, to_v) != (want_h, want_v),
        confirmed,
        elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    })
}

/// Manda um movimento relativo de um eixo e espera o motord regravar a posição (fim do movimento).
/// `Ok(true)` = terminou; `Ok(false)` = passou do prazo sem regravar.
fn step(axis: &str, delta: i32) -> Result<bool, PtzError> {
    if delta == 0 {
        return Ok(true);
    }
    let direction = if delta > 0 { "forward" } else { "reverse" };
    let units = delta.unsigned_abs();
    let command = format!("{axis} {direction} {units}");
    let before = position_mtime();
    send_event(&command)?;
    let deadline = Instant::now() + MOVE_BASE + MOVE_PER_UNIT * units;
    while Instant::now() < deadline {
        thread::sleep(POLL);
        if position_mtime() != before {
            thread::sleep(SETTLE);
            return Ok(true);
        }
    }
    eprintln!("camapi: motord nao confirmou '{command}' no prazo");
    Ok(false)
}

fn send_event(command: &str) -> Result<(), PtzError> {
    fs::write(EVENT, format!("{command}\n")).map_err(|e| PtzError::Io(format!("{EVENT}: {e}")))
}

/// Hora da última gravação de /var/run/position (o tmpfs guarda com nanossegundos).
fn position_mtime() -> Option<SystemTime> {
    fs::metadata(POSITION).and_then(|m| m.modified()).ok()
}

pub fn read_position() -> Option<(i32, i32)> {
    parse_position(&fs::read_to_string(POSITION).ok()?)
}

/// "4 -20 " -> (4, -20)
fn parse_position(s: &str) -> Option<(i32, i32)> {
    let mut it = s.split_whitespace().map(|n| n.parse::<i32>().ok());
    Some((it.next()??, it.next()??))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_a_posicao_do_motord() {
        assert_eq!(parse_position("4 -20 "), Some((4, -20)));
        assert_eq!(parse_position("-260 45"), Some((-260, 45)));
        assert_eq!(parse_position(""), None);
        assert_eq!(parse_position("4"), None);
    }

    #[test]
    fn erros_tem_codigo_http() {
        assert_eq!(PtzError::Busy.http(), (409, "ptz_busy"));
        assert_eq!(PtzError::NotRunning.http().0, 503);
    }
}
