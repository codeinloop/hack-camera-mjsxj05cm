//! Processos da câmera, lidos de /proc (a câmera não tem `pgrep`, e `pidof` abriria processo).

use std::fs;
use std::sync::Mutex;

/// Ticks por segundo de /proc/<pid>/stat. No Linux de ARM é sempre 100.
const USER_HZ: f64 = 100.0;

/// PID do primeiro processo com esse nome (o `comm`, até 15 caracteres).
pub fn find_pid(name: &str) -> Option<u32> {
    fs::read_dir("/proc").ok()?.flatten().find_map(|entry| {
        let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
        let comm = fs::read_to_string(entry.path().join("comm")).ok()?;
        (comm.trim_end() == name).then_some(pid)
    })
}

/// Lembra o PID de um processo. Varrer o /proc inteiro custa ~13 ms de CPU na câmera (medido);
/// conferir o PID lembrado é uma leitura só. Só varre de novo se o processo morreu ou não existe.
pub struct PidCache {
    name: &'static str,
    last: Mutex<Option<u32>>,
}

impl PidCache {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            last: Mutex::new(None),
        }
    }

    pub fn get(&self) -> Option<u32> {
        let Ok(mut last) = self.last.lock() else {
            return find_pid(self.name);
        };
        if let Some(pid) = *last
            && has_name(pid, self.name)
        {
            return Some(pid);
        }
        *last = find_pid(self.name);
        *last
    }
}

fn has_name(pid: u32, name: &str) -> bool {
    fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|comm| comm.trim_end() == name)
}

/// Há quantos segundos o processo está rodando.
pub fn age_s(pid: u32) -> Option<f64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let uptime = fs::read_to_string("/proc/uptime").ok()?;
    let uptime: f64 = uptime.split_whitespace().next()?.parse().ok()?;
    Some(uptime - start_ticks(&stat)? as f64 / USER_HZ)
}

/// Campo 22 (starttime) de /proc/<pid>/stat. Conta a partir do ")" porque o nome pode ter espaço.
fn start_ticks(stat: &str) -> Option<u64> {
    let after_comm = &stat[stat.rfind(')')? + 1..];
    // depois do ")" vêm os campos 3, 4, ...; o 22 é o 20º desses
    after_comm.split_whitespace().nth(19)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_o_inicio_do_processo() {
        let stat = "1528 (cam api) S 1 1527 617 0 -1 4194560 120 0 0 0 33 60 0 0 20 0 11 0 10559012 5873664 149 4294967295";
        assert_eq!(start_ticks(stat), Some(10559012));
        assert_eq!(start_ticks("lixo"), None);
    }
}
