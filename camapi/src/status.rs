//! Coleta do /v1/status. Tudo lido direto de /proc e /sys (sem abrir processo), menos o
//! modo noturno, que só o `mortoxc` sabe ler. Cada item que falhar vira `null` no JSON;
//! um item quebrado não derruba o status inteiro.

use std::fs;

use serde_json::{Value, json};

use crate::clock::{self, ClockSync};
use crate::cpu::CpuSampler;
use crate::night;
use crate::ptz::Ptz;

const TEMP_PATH: &str = "/sys/devices/virtual/mstar/msys/TEMP_R";
const VENC_PATH: &str = "/proc/mi_modules/mi_venc/mi_venc0";
const WIFI_IFACE: &str = "wlan0";
const RTSP_PORT: u16 = 8554;
/// Canais do encoder: 1 = principal (H.265 1080p), 2 = substream. O 0 é o JPEG; não mexer.
const VENC_MAIN: u32 = 1;
const VENC_SUB: u32 = 2;

pub fn collect(cpu: &CpuSampler, camapi_uptime_s: u64, ptz: &Ptz, clock_sync: &ClockSync) -> Value {
    let meminfo = read("/proc/meminfo");
    let venc = read(VENC_PATH);
    let tcp = read("/proc/net/tcp").map(|t| parse_tcp(&t, RTSP_PORT));
    let wireless = read("/proc/net/wireless").and_then(|w| parse_wireless(&w, WIFI_IFACE));
    let ptz = ptz.state();
    let wall = clock::now();
    let last_sync = clock_sync.last();

    json!({
        "camapi": {
            "version": env!("CARGO_PKG_VERSION"),
            "uptime_s": camapi_uptime_s,
            "rss_kb": read("/proc/self/status").and_then(|s| parse_kb_field(&s, "VmRSS")),
        },
        "system": {
            "temp_c": read(TEMP_PATH).and_then(|t| parse_temp(&t)),
            "mem_avail_kb": meminfo.as_deref().and_then(|m| parse_kb_field(m, "MemAvailable")),
            "mem_total_kb": meminfo.as_deref().and_then(|m| parse_kb_field(m, "MemTotal")),
            "uptime_s": read("/proc/uptime").and_then(|u| parse_uptime(&u)),
            "cpu_busy_pct": cpu.busy_pct(),
        },
        "video": {
            "main": venc.as_deref().and_then(|v| parse_venc(v, VENC_MAIN)).map(venc_json),
            "sub": venc.as_deref().and_then(|v| parse_venc(v, VENC_SUB)).map(venc_json),
            "rtsp_clients": tcp.map(|t| t.clients),
            "rtsp_sendq_bytes": tcp.map(|t| t.sendq_bytes),
        },
        "wifi": {
            "bitrate_mbps": wifi_bitrate_bps(WIFI_IFACE).map(|bps| f64::from(bps) / 1e6),
            "signal_dbm": wireless.map(|w| w.signal_dbm),
            "noise_dbm": wireless.map(|w| w.noise_dbm),
        },
        "ptz": {
            "motord": ptz.motord,
            "calibrating": ptz.calibrating,
            "h": ptz.position.map(|p| p.0),
            "v": ptz.position.map(|p| p.1),
        },
        "night_mode": night::cached().map(|m| m.name()),
        "sd_mounted": read("/proc/mounts").map(|m| is_mounted(&m, "/mnt/sdcard")),
        "clock": {
            "local": wall.text,
            "synced": wall.synced,
            "last_sync": last_sync.map(|r| json!({
                "source": r.source,
                "adjust_s": r.adjust_s,
                "ago_s": r.at.elapsed().as_secs(),
            })),
        },
    })
}

fn read(path: &str) -> Option<String> {
    fs::read_to_string(path).ok()
}

/// "Temperature 78" -> 78
fn parse_temp(s: &str) -> Option<i32> {
    s.split_whitespace().last()?.parse().ok()
}

/// Linha "Chave:   12345 kB" de /proc/meminfo ou /proc/self/status.
fn parse_kb_field(s: &str, key: &str) -> Option<u64> {
    s.lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))
        .and_then(|rest| rest.split_whitespace().next()?.parse().ok())
}

fn parse_uptime(s: &str) -> Option<f64> {
    s.split_whitespace().next()?.parse().ok()
}

#[derive(Debug, PartialEq)]
struct VencChn {
    fps: f64,
    kbps: u32,
}

fn venc_json(c: VencChn) -> Value {
    json!({ "fps": c.fps, "kbps": c.kbps })
}

/// Tabela do mi_venc0 que começa no cabeçalho com "Fps_1s"; as colunas são achadas pelo nome.
fn parse_venc(s: &str, chn: u32) -> Option<VencChn> {
    let mut lines = s.lines().skip_while(|l| !l.contains("Fps_1s"));
    let header: Vec<&str> = lines.next()?.split_whitespace().collect();
    let fps_col = header.iter().position(|&h| h == "Fps_1s")?;
    for line in lines {
        let cols: Vec<&str> = line.split_whitespace().collect();
        let Some(id) = cols.first().and_then(|c| c.parse::<u32>().ok()) else {
            break; // fim da tabela
        };
        if id == chn {
            return Some(VencChn {
                fps: cols.get(fps_col)?.parse().ok()?,
                kbps: cols.get(fps_col + 1)?.parse().ok()?,
            });
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TcpPort {
    clients: u32,
    sendq_bytes: u64,
}

/// Conexões ESTABLISHED (st 01) na porta local `port`, e a soma da fila de envio (tx_queue).
fn parse_tcp(s: &str, port: u16) -> TcpPort {
    let mut out = TcpPort {
        clients: 0,
        sendq_bytes: 0,
    };
    for line in s.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        let (Some(local), Some(state), Some(queues)) = (cols.get(1), cols.get(3), cols.get(4))
        else {
            continue;
        };
        let local_port = local
            .rsplit(':')
            .next()
            .and_then(|p| u16::from_str_radix(p, 16).ok());
        if local_port != Some(port) || *state != "01" {
            continue;
        }
        out.clients += 1;
        let tx = queues
            .split(':')
            .next()
            .and_then(|q| u64::from_str_radix(q, 16).ok());
        out.sendq_bytes += tx.unwrap_or(0);
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct WifiLevels {
    signal_dbm: i32,
    noise_dbm: i32,
}

/// Linha " wlan0: 0000  100.  -37   -63  ..." de /proc/net/wireless (alguns drivers põem "." no fim).
fn parse_wireless(s: &str, iface: &str) -> Option<WifiLevels> {
    let prefix = format!("{iface}:");
    let line = s.lines().find(|l| l.trim_start().starts_with(&prefix))?;
    let cols: Vec<&str> = line.split_whitespace().collect();
    let num = |i: usize| cols.get(i)?.trim_end_matches('.').parse::<i32>().ok();
    Some(WifiLevels {
        signal_dbm: num(3)?,
        noise_dbm: num(4)?,
    })
}

fn is_mounted(mounts: &str, mountpoint: &str) -> bool {
    mounts
        .lines()
        .any(|l| l.split_whitespace().nth(1) == Some(mountpoint))
}

/// Taxa do link Wi-Fi em bit/s, pelo mesmo ioctl que o `iwconfig` usa (SIOCGIWRATE).
#[cfg(target_os = "linux")]
fn wifi_bitrate_bps(iface: &str) -> Option<u32> {
    const SIOCGIWRATE: u32 = 0x8B21;
    // struct iwreq: nome da interface (16) + union iwreq_data (16). Para a taxa, a union é um
    // iw_param { s32 value; u8 fixed; u8 disabled; u16 flags }.
    #[repr(C)]
    struct IwReq {
        name: [u8; 16],
        value: i32,
        fixed: u8,
        disabled: u8,
        flags: u16,
        _rest: [u8; 8],
    }
    let bytes = iface.as_bytes();
    if bytes.len() >= 16 {
        return None;
    }
    let mut req = IwReq {
        name: [0; 16],
        value: 0,
        fixed: 0,
        disabled: 0,
        flags: 0,
        _rest: [0; 8],
    };
    req.name[..bytes.len()].copy_from_slice(bytes);
    // SAFETY: socket/ioctl/close com um descritor próprio, fechado em todos os caminhos; `req`
    // tem o tamanho e o layout de struct iwreq e vive até o fim da chamada.
    let ok = unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0);
        if fd < 0 {
            return None;
        }
        let r = libc::ioctl(fd, SIOCGIWRATE as _, &mut req as *mut IwReq);
        libc::close(fd);
        r == 0
    };
    (ok && req.value > 0).then_some(req.value as u32)
}

#[cfg(not(target_os = "linux"))]
fn wifi_bitrate_bps(_iface: &str) -> Option<u32> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    // Amostras reais da câmera (2026-12-08).
    const VENC: &str = "\
ChnId  State  EnPred  base  enhance MaxStreamCnt  FrameIdx GardientH GardientV  Fps_1s    kbps  Fps10s    kbps
    0      2       0     0        0            3         3         0         0   10.00    8862   10.00    8898
    1      2       0     0        0            3         3        14        16   20.01    1496   20.00    1044
    2      0       0     0        0            3         4         0         0   20.00     212   20.00     105
ChnId  RingBufStartLine  RingBufHeight
    1      0      0
";
    const TCP: &str = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000:216A 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 7483075 1 c10d4c00 100 0 0 10 0
   1: 00000000:0017 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 2560 1 c10d4000 100 0 0 10 0
   2: EA0200C0:216A 4C0200C0:9C1E 01 0000A000:00000000 01:00000014 00000000     0        0 1234 2 c0000000 20 4 30 10 -1
   3: EA0200C0:0017 0A0200C0:D431 01 00000000:00000000 02:000AF0E0 00000000     0        0 5678 2 c0000000 20 4 30 10 -1
";
    const WIRELESS: &str = "\
Inter-| sta-|   Quality        |   Discarded packets               | Missed | WE
 face | tus | link level noise |  nwid  crypt   frag  retry   misc | beacon | 22
 wlan0: 0000  100.  -37   -63        0      0      0      0      0        0
";

    #[test]
    fn le_o_encoder_pelo_nome_da_coluna() {
        assert_eq!(
            parse_venc(VENC, 1),
            Some(VencChn {
                fps: 20.01,
                kbps: 1496
            })
        );
        assert_eq!(
            parse_venc(VENC, 2),
            Some(VencChn {
                fps: 20.0,
                kbps: 212
            })
        );
        assert_eq!(parse_venc(VENC, 7), None);
        assert_eq!(parse_venc("sem tabela", 1), None);
    }

    #[test]
    fn conta_so_clientes_rtsp_conectados() {
        assert_eq!(
            parse_tcp(TCP, 8554),
            TcpPort {
                clients: 1,
                sendq_bytes: 0xA000
            }
        );
        assert_eq!(
            parse_tcp(TCP, 80),
            TcpPort {
                clients: 0,
                sendq_bytes: 0
            }
        );
    }

    #[test]
    fn le_sinal_e_ruido_do_wifi() {
        assert_eq!(
            parse_wireless(WIRELESS, "wlan0"),
            Some(WifiLevels {
                signal_dbm: -37,
                noise_dbm: -63
            })
        );
        assert_eq!(parse_wireless(WIRELESS, "eth0"), None);
    }

    #[test]
    fn le_os_arquivos_pequenos() {
        assert_eq!(parse_temp("Temperature 78\n"), Some(78));
        assert_eq!(
            parse_kb_field(
                "MemTotal:          40724 kB\nMemAvailable:      16140 kB\n",
                "MemAvailable"
            ),
            Some(16140)
        );
        assert_eq!(parse_kb_field("VmRSS:\t     612 kB\n", "VmRSS"), Some(612));
        assert_eq!(parse_uptime("105306.85 84723.29\n"), Some(105306.85));
        assert!(is_mounted(
            "/dev/mmcblk0p1 /mnt/sdcard vfat rw 0 0\n",
            "/mnt/sdcard"
        ));
        assert!(!is_mounted(
            "/dev/mmcblk0p1 /mnt/sdcard2 vfat rw 0 0\n",
            "/mnt/sdcard"
        ));
    }
}
