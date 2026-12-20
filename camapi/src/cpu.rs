//! Uso de CPU: uma thread lê /proc/stat a cada período e guarda o último % ocupado.
//! Assim o /v1/status responde na hora, sem esperar uma amostra.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

const UNKNOWN: u32 = u32::MAX;

pub struct CpuSampler {
    busy_permille: Arc<AtomicU32>,
}

impl CpuSampler {
    pub fn start(period: Duration) -> Self {
        let cell = Arc::new(AtomicU32::new(UNKNOWN));
        let out = Arc::clone(&cell);
        let spawned = thread::Builder::new()
            .name("cpu".into())
            .stack_size(64 * 1024)
            .spawn(move || {
                let mut prev = read_times();
                loop {
                    thread::sleep(period);
                    let cur = read_times();
                    if let Some(p) = prev.zip(cur).and_then(|(a, b)| busy_permille(a, b)) {
                        out.store(p, Ordering::Relaxed);
                    }
                    prev = cur;
                }
            });
        if let Err(e) = spawned {
            eprintln!("camapi: sem amostragem de CPU: {e}");
        }
        Self {
            busy_permille: cell,
        }
    }

    pub fn busy_pct(&self) -> Option<f64> {
        let v = self.busy_permille.load(Ordering::Relaxed);
        (v != UNKNOWN).then(|| f64::from(v) / 10.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct CpuTimes {
    total: u64,
    idle: u64,
}

fn read_times() -> Option<CpuTimes> {
    parse_cpu_line(&std::fs::read_to_string("/proc/stat").ok()?)
}

/// Primeira linha de /proc/stat: `cpu user nice system idle iowait irq softirq ...`.
/// Ocioso = idle + iowait.
fn parse_cpu_line(stat: &str) -> Option<CpuTimes> {
    let mut fields = stat.lines().next()?.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    let vals: Vec<u64> = fields.map(|s| s.parse().ok()).collect::<Option<_>>()?;
    let idle = vals.get(3)? + vals.get(4).copied().unwrap_or(0);
    Some(CpuTimes {
        total: vals.iter().sum(),
        idle,
    })
}

fn busy_permille(a: CpuTimes, b: CpuTimes) -> Option<u32> {
    let dt = b.total.checked_sub(a.total).filter(|&d| d > 0)?;
    let di = b.idle.checked_sub(a.idle)?.min(dt);
    u32::try_from((dt - di) * 1000 / dt).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_a_linha_da_camera() {
        let t = parse_cpu_line("cpu  325211 0 1614340 6970853 2 0 118798 0 0 0\ncpu0 1 2 3 4\n")
            .unwrap();
        assert_eq!(t.idle, 6970855);
        assert_eq!(t.total, 325211 + 1614340 + 6970853 + 2 + 118798);
    }

    #[test]
    fn calcula_o_percentual_ocupado() {
        let a = CpuTimes {
            total: 1000,
            idle: 700,
        };
        let b = CpuTimes {
            total: 2000,
            idle: 1400,
        };
        assert_eq!(busy_permille(a, b), Some(300));
        assert_eq!(busy_permille(a, a), None);
    }
}
