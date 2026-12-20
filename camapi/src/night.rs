//! Modo noturno (IR-cut + luz IR), guardado na nvram do mortox. Muda ao vivo em ~1–3 s e
//! continua valendo depois de reboot.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::cmd;

const MORTOXC: &str = "/mnt/data/bin/mortoxc";
const TIMEOUT: Duration = Duration::from_secs(3);
/// Perguntar ao mortoxc custa ~10 ms de CPU (abre um processo), e o /v1/status mostra o modo a
/// cada consulta. O valor só muda quando alguém grava: o `set` daqui atualiza na hora; o prazo
/// cobre quem gravar por fora (mortoxc pelo telnet).
const CACHE_TTL: Duration = Duration::from_secs(60);

/// Última leitura da nvram e quando foi feita.
static LAST: Mutex<Option<(Instant, NightMode)>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NightMode {
    Auto,
    Day,
    Night,
}

impl NightMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Day => "day",
            Self::Night => "night",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "auto" => Some(Self::Auto),
            "day" => Some(Self::Day),
            "night" => Some(Self::Night),
            _ => None,
        }
    }

    /// Valor da nvram: 0 auto, 1 sempre dia, 2 sempre noite.
    fn code(self) -> u8 {
        match self {
            Self::Auto => 0,
            Self::Day => 1,
            Self::Night => 2,
        }
    }

    fn from_code(code: &str) -> Option<Self> {
        match code.trim() {
            "0" => Some(Self::Auto),
            "1" => Some(Self::Day),
            "2" => Some(Self::Night),
            _ => None,
        }
    }
}

/// Lê da nvram agora (e guarda para o `cached`).
pub fn get() -> Option<NightMode> {
    let out = cmd::run(MORTOXC, &["get", "nvram", "default", "night_mode"], TIMEOUT)?;
    let mode = NightMode::from_code(&out.stdout)?;
    if let Ok(mut last) = LAST.lock() {
        *last = Some((Instant::now(), mode));
    }
    Some(mode)
}

/// A leitura do último minuto, ou uma nova.
pub fn cached() -> Option<NightMode> {
    if let Ok(last) = LAST.lock()
        && let Some((at, mode)) = *last
        && at.elapsed() < CACHE_TTL
    {
        return Some(mode);
    }
    get()
}

/// Grava e relê para confirmar.
pub fn set(mode: NightMode) -> Result<NightMode, String> {
    let code = mode.code().to_string();
    let out = cmd::run(
        MORTOXC,
        &["set", "nvram", "default", "night_mode", &code],
        TIMEOUT,
    )
    .ok_or("mortoxc nao respondeu")?;
    if !out.success {
        return Err("mortoxc recusou o comando".into());
    }
    match get() {
        Some(now) if now == mode => Ok(now),
        Some(now) => Err(format!("gravou, mas a nvram diz {}", now.name())),
        None => Err("gravou, mas nao deu para reler".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nomes_e_codigos_batem() {
        for m in [NightMode::Auto, NightMode::Day, NightMode::Night] {
            assert_eq!(NightMode::from_name(m.name()), Some(m));
            assert_eq!(NightMode::from_code(&format!("{}\n", m.code())), Some(m));
        }
        assert_eq!(NightMode::from_name("Night"), None);
        assert_eq!(NightMode::from_code("3"), None);
    }
}
