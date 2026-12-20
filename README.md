# hack-camera-mjsxj05cm

> De-cloud the **Xiaomi MJSXJ05CM** (internal id `chuangmi.camera.ipc019`) over UART: full
> backup → a rootfs with LAN telnet → local RTSP, no Xiaomi cloud. Replicable, step by step.
>
> 🇧🇷 **Versão em português: [README.pt.md](README.pt.md)**

This is an **internal CodeInLoop** guide so a teammate can reach the **same result as our
pilot camera** and so the team can judge **whether the soldering route is worth it** across a
fleet. Everything here is the *method* and *our own tooling* — **no Xiaomi firmware is shipped**
(see [NOTICE.md](NOTICE.md)).

## ⚠️ Read first — risks you accept
Soldering + firmware flashing on hardware you own. By following this you accept:

| Risk | Why | Mitigation |
|---|---|---|
| **Brick** (camera won't boot) | a bad write to KERNEL/ROOTFS | take the **full verified backup FIRST** (step 3); recover with an SPI programmer (step 9) |
| **Dead flash / UART** | **feeding 5 V** into a 3.3 V line | UART adapter **set to 3.3 V**, never 5 V on TX/RX |
| **Board damage** | heat / bridged pads while soldering | low-temp iron, or use the **solderless jig** (`hardware/jig`) |
| **Warranty void** | you modified the firmware | expected; these are *your* devices |
| **Loss of cloud features** | de-cloud removes the Mi app/cloud | that's the point — control is local (RTSP + `camapi`) |

There is **no software-only (no-open) first-root** on this model — all three channels (SD DFU,
app/cloud OTA, LAN miIO) are cryptographically signed/closed. **UART is the only first-root
path.** That is exactly what the team is here to evaluate.

## Target hardware
| | |
|---|---|
| Model | Xiaomi MJSXJ05CM (IPC019), fw `4.3.9_0445` |
| SoC | SigmaStar **SSC323**, ARMv7, uClibc, kernel 4.9.84 |
| Flash | 16 MiB SPI NOR |
| UART | **115200 8N1, 3.3 V**; U-Boot prompt `SigmaStar #` |

**Flash layout (MTD):** `BOOT 0x0` · `KERNEL 0x50000` · `ROOTFS 0x250000` (squashfs, span `0x760000`) · `DATA 0x9b0000` (jffs2, writable) · `CONFIG 0xfe0000` · `FACTORY 0xff0000`. We only touch **ROOTFS**.

## What you get
- Root over **LAN telnet** (busybox `telnetd`, root, no password).
- **De-clouded**: Mi cloud daemons kept down; the camera never phones home.
- **Local RTSP** `rtsp://<CAMERA_IP>:8554/mainstream`, pulled into MediaMTX/go2rtc on your LAN.
- `camapi`: a tiny HTTP API on the camera (clock, night mode, PTZ, bitrate, status).

## The method (10 min read): [docs/en/tutorial.md](docs/en/tutorial.md)
0. Bill of materials → 1. Solder/attach UART → 2. Reach U-Boot → **3. Full backup (mandatory)**
→ 4. Build the patched rootfs (the recipe) → 5. Flash ROOTFS → 6. Boot & telnet → 7. Make it
persistent & de-cloud → 8. Stream to your homelab → 9. Recovery / unbrick.

## Repo map
| Path | What |
|---|---|
| `docs/en`, `docs/pt` | the tutorial (English / Português) |
| `docs/camera-control-spec.md` | camera ↔ homelab architecture reference (PT) |
| `tools/` | UART/flash scripts (PowerShell) + rootfs build recipe (bash/WSL) |
| `camapi/` | our Rust HTTP control tool (source) |
| `overlay/` | pull the RTSP into MediaMTX/go2rtc + burn a logo downstream |
| `hardware/jig/` | 3D-printable solderless UART holder |

> **Placeholders:** scripts/configs use `<CAMERA_IP>`, `<HOMELAB_IP>`, `<GATEWAY>`, `<LAN_SUBNET>`,
> `$REPO`/`%REPO%`. Replace with your own values. No real IPs or secrets are in this repo.
