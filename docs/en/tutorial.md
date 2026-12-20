# Tutorial — de-cloud the MJSXJ05CM over UART

Follow top to bottom. Scripts live in `tools/` (PowerShell on Windows for serial; bash in WSL
for the rootfs recipe). Replace `<CAMERA_IP>`, `$REPO` etc. with your values. **Do step 3 (backup)
before anything destructive.**

---
## 0. Bill of materials
- **USB‑UART adapter at 3.3 V** (CP2102 / CH340). Lines used: **TX, RX, GND** (115200 8N1).
- Fine-tip soldering iron + thin wire **or** the solderless **`hardware/jig`** (3D-printed holder
  with pogo pins).
- A **microSD** (for the flash step; the camera reads the new rootfs from it).
- Windows (the serial scripts are PowerShell) + **WSL** (Ubuntu) for `unsquashfs`/`mksquashfs`.
- For recovery only: an **SPI flash programmer** (CH341A clip, or `flashrom` + an RP2040 running
  `serprog` — see `tools/`).

## 1. Open the camera & attach UART
1. Open the housing and expose the mainboard. The UART pads are a 3‑pad row (TX / RX / GND).
2. **Set your adapter to 3.3 V.** Wire **adapter TX → cam RX**, **adapter RX → cam TX**, **GND → GND**.
   Do **not** connect VCC — the camera is powered by its own USB.
3. **Never put 5 V on TX/RX** — it kills the flash/UART. If unsure, confirm 3.3 V with a meter.
4. No-solder option: print `hardware/jig` and hold the pads with pogo pins.

> The pilot is already wired; for the fleet eval, this step is the whole question — time it.

## 2. Reach the U-Boot prompt
Power the camera with the adapter connected and spam Enter/Ctrl-C to break into U-Boot.
```powershell
# watch a normal boot (sends nothing):
pwsh tools/listen-boot.ps1 -Port COM7 -Seconds 60
# break into U-Boot and confirm (read-only, runs help/version):
pwsh tools/uboot-readonly.ps1 -Minutes 2
```
You want the prompt `SigmaStar #`. `version` should show U-Boot 2015.01 (ipc019).

## 3. Full backup — MANDATORY
Dump all 16 MiB over the console **before touching anything**. CRC-verified, resumable.
```powershell
pwsh tools/flash-dump-serial.ps1 -Port COM7 -Start 0 -Count 16
# -> backup/flash-full-YYYYMMDD-HHMMSS.bin  (keep this safe; it is your unbrick image)
```
This file contains **your device's secrets** (Wi‑Fi, keys, MAC). **Never commit or share it.**

## 4. Build the patched rootfs (the recipe)
We change **only three things** vs the stock `4.3.9_0445` rootfs: add a static busybox at
`/usr/bin/bbx`, symlink `/bin/telnetd → ../usr/bin/bbx`, and append a hook to `/etc/init.d/S60service`
that starts `telnetd` and runs `post_init.sh`. Nothing else.

**4.1** Carve the ROOTFS partition out of your dump (offset `0x250000`, length `0x760000`):
```bash
# in WSL, from the repo root ($REPO)
mkdir -p backup/parts
dd if=backup/flash-full-*.bin of=backup/parts/rootfs.bin bs=1 skip=$((0x250000)) count=$((0x760000))
```
**4.2** Get + verify busybox source and the tools (one-time):
```bash
bash tools/prep.sh          # jefferson (for DATA) + busybox-1.36.1 source, sha256-checked
```
**4.3** Build the static ARMv7 busybox with `telnetd`:
```bash
bash tools/build_bb.sh      # -> ~/camcam-out/busybox-armv7-static
```
**4.4** Build the patched rootfs image (unsquashfs → patch → mksquashfs, with size/CRC checks):
```bash
sudo bash tools/build_rootfs.sh   # -> build/rootfs-0445-telnet.bin (+ .sha256)
```
The script prints the image size (must be ≤ `0x760000`), the U-Boot `crc32`, and the sha256.
**Write those down** — the flash step verifies against them.

## 5. Flash the patched ROOTFS
The camera reads the new image from a **microSD** (safer than a long serial transfer).
1. Copy `build/rootfs-0445-telnet.bin` to a FAT microSD as **`rootfs.bin`**. Insert it in the camera.
2. Dry-run first (reaches prompt, loads from SD, verifies CRC, **does not erase**):
```powershell
pwsh tools/flash-rootfs-serial.ps1 -Port COM7 -WhatIf
```
3. If CRC matches, run for real (erases + writes **only** ROOTFS, then reads back and re-verifies):
```powershell
pwsh tools/flash-rootfs-serial.ps1 -Port COM7 -ImgLen 0x667000 -ImgCrc <crc_from_step_4.4>
```
The script aborts **before** erasing unless the SD image matches `-ImgLen`/`-ImgCrc` exactly.

## 6. First boot & telnet in
```powershell
pwsh tools/listen-boot.ps1 -Port COM7 -Seconds 90   # watch it boot; note the wlan0 IP
```
Then from your PC: `telnet <CAMERA_IP>` → login `root`, **no password**. You now have a root shell.

## 7. Make it persistent & de-cloud
`/mnt/data` (jffs2) survives reboots. Drop the boot hook there; the baked `S60service` runs it
every boot. It keeps the Mi cloud daemons down and brings up RTSP + `camapi`.
```powershell
# push the hook + make it executable (over telnet)
pwsh tools/push-file.ps1 -CameraIP <CAMERA_IP> -Local tools/post_init.sh -Remote /mnt/data/scripts/post_init.sh
pwsh tools/telnet-run.ps1 -CameraIP <CAMERA_IP> -Commands @('chmod +x /mnt/data/scripts/post_init.sh','sync')
```
What `post_init.sh` does each boot: unsticks/keeps **miio_* cloud daemons** down, enables
`rtsp-server`/`framegrabber`/`camapi`, de-brands the OSD (removes the “MI” logo), tunes the TCP
send buffer for live555, and sets the clock from an HTTP `Date` header (no NTP/WAN needed).
Reboot and confirm the camera streams and never reaches the cloud.

## 8. Deploy `camapi` & stream to your homelab
```powershell
pwsh tools/deploy-camapi.ps1 -CameraIP <CAMERA_IP>   # pushes the camapi binary + enables the service
```
`camapi` serves `http://<CAMERA_IP>:8080` (clock sync, night mode, PTZ, bitrate, status — see
`camapi/README.md`). The video is `rtsp://<CAMERA_IP>:8554/mainstream`.

Pull it into your LAN media server (**only one connection to the camera** — its Wi‑Fi is weak):
see `overlay/` for MediaMTX (`mediamtx-camxiaomi.yml`) or go2rtc (`go2rtc-camxiaomi.yaml`) snippets,
and an optional downstream logo overlay. Full architecture: `docs/camera-control-spec.md`.

## 9. Recovery / unbrick
If a write goes wrong and U-Boot won't come up, reflash the **full backup** from step 3 straight
to the SPI chip with an external programmer:
```bash
# CH341A clip, or flashrom + RP2040 serprog (flash tools/serprog_waveshare_rp2040_zero.uf2)
flashrom -p <programmer> -w backup/flash-full-YYYYMMDD-HHMMSS.bin
```
That is why step 3 is non-negotiable: with the backup, a brick is always recoverable.

---
### Credits / prior art
The SigmaStar IPC009/IPC019 community hacks informed this work. We ship only our own scripts and
a recipe; follow their repos for the broader ecosystem (telnet-on firmwares, ONVIF, PTZ `motord`).
