# Tutorial — de-cloud da MJSXJ05CM via UART

Siga de cima pra baixo. Os scripts estão em `tools/` (PowerShell no Windows pro serial; bash no
WSL pra receita do rootfs). Troque `<CAMERA_IP>`, `$REPO` etc. pelos seus valores. **Faça o passo 3
(backup) antes de qualquer coisa destrutiva.**

---
## 0. Materiais
- **Adaptador USB‑UART em 3,3 V** (CP2102 / CH340). Linhas: **TX, RX, GND** (115200 8N1).
- Ferro de solda de ponta fina + fio fino **ou** o **`hardware/jig`** sem solda (suporte 3D com
  pogo pins).
- Um **microSD** (pro passo de gravação; a câmera lê o novo rootfs dele).
- Windows (os scripts de serial são PowerShell) + **WSL** (Ubuntu) pro `unsquashfs`/`mksquashfs`.
- Só pra recuperação: um **gravador SPI** (clip CH341A, ou `flashrom` + um RP2040 rodando
  `serprog` — ver `tools/`).

## 1. Abrir a câmera & conectar o UART
1. Abra a carcaça e exponha a placa. Os pads do UART são uma fileira de 3 (TX / RX / GND).
2. **Deixe o adaptador em 3,3 V.** Ligue **TX do adaptador → RX da cam**, **RX do adaptador → TX da
   cam**, **GND → GND**. **Não** ligue o VCC — a câmera é alimentada pelo USB dela.
3. **Nunca ponha 5 V no TX/RX** — mata a flash/UART. Na dúvida, confirme 3,3 V no multímetro.
4. Opção sem solda: imprima o `hardware/jig` e segure os pads com pogo pins.

> A cobaia já está soldada; pra avaliação da frota, **este passo é a pergunta toda** — cronometre.

## 2. Chegar no prompt do U-Boot
Ligue a câmera com o adaptador conectado e martele Enter/Ctrl-C pra interromper o U-Boot.
```powershell
# assistir um boot normal (não envia nada):
pwsh tools/listen-boot.ps1 -Port COM7 -Seconds 60
# interromper o U-Boot e confirmar (só leitura, roda help/version):
pwsh tools/uboot-readonly.ps1 -Minutes 2
```
Você quer o prompt `SigmaStar #`. `version` deve mostrar U-Boot 2015.01 (ipc019).

## 3. Backup completo — OBRIGATÓRIO
Dumpe os 16 MiB pelo console **antes de mexer em qualquer coisa**. Verificado por CRC, resumível.
```powershell
pwsh tools/flash-dump-serial.ps1 -Port COM7 -Start 0 -Count 16
# -> backup/flash-full-AAAAMMDD-HHMMSS.bin  (guarde bem; é a sua imagem de desbrick)
```
Esse arquivo tem **os segredos do SEU device** (Wi‑Fi, chaves, MAC). **Nunca versione nem compartilhe.**

## 4. Gerar o rootfs com telnet (a receita)
Mudamos **só três coisas** vs o rootfs stock `4.3.9_0445`: um busybox estático em `/usr/bin/bbx`,
um symlink `/bin/telnetd → ../usr/bin/bbx`, e um hook no `/etc/init.d/S60service` que sobe o
`telnetd` e roda o `post_init.sh`. Nada além disso.

**4.1** Recorte a partição ROOTFS do seu dump (offset `0x250000`, tamanho `0x760000`):
```bash
# no WSL, a partir da raiz do repo ($REPO)
mkdir -p backup/parts
dd if=backup/flash-full-*.bin of=backup/parts/rootfs.bin bs=1 skip=$((0x250000)) count=$((0x760000))
```
**4.2** Baixe + verifique o fonte do busybox e as ferramentas (uma vez):
```bash
bash tools/prep.sh          # jefferson (pro DATA) + fonte busybox-1.36.1, com sha256
```
**4.3** Compile o busybox estático ARMv7 com `telnetd`:
```bash
bash tools/build_bb.sh      # -> ~/camcam-out/busybox-armv7-static
```
**4.4** Gere a imagem do rootfs modificado (unsquashfs → patch → mksquashfs, com checagem de tamanho/CRC):
```bash
sudo bash tools/build_rootfs.sh   # -> build/rootfs-0445-telnet.bin (+ .sha256)
```
O script imprime o tamanho (tem que ser ≤ `0x760000`), o `crc32` (U-Boot) e o sha256.
**Anote** — o passo de gravação confere contra eles.

## 5. Gravar o ROOTFS modificado
A câmera lê a nova imagem de um **microSD** (mais seguro que uma transferência serial longa).
1. Copie `build/rootfs-0445-telnet.bin` pra um microSD FAT como **`rootfs.bin`**. Ponha na câmera.
2. Primeiro um dry-run (chega no prompt, carrega do SD, confere CRC, **não apaga**):
```powershell
pwsh tools/flash-rootfs-serial.ps1 -Port COM7 -WhatIf
```
3. Se o CRC bater, rode pra valer (apaga + grava **só** o ROOTFS, depois relê e re-verifica):
```powershell
pwsh tools/flash-rootfs-serial.ps1 -Port COM7 -ImgLen 0x667000 -ImgCrc <crc_do_passo_4.4>
```
O script aborta **antes** de apagar se a imagem do SD não bater exatamente com `-ImgLen`/`-ImgCrc`.

## 6. Primeiro boot & telnet
```powershell
pwsh tools/listen-boot.ps1 -Port COM7 -Seconds 90   # assista o boot; anote o IP do wlan0
```
Do PC: `telnet <CAMERA_IP>` → login `root`, **sem senha**. Pronto, shell root.

## 7. Tornar persistente & de-cloud
`/mnt/data` (jffs2) sobrevive a reboot. Ponha o hook lá; o `S60service` embutido roda ele todo
boot. Ele mantém os daemons da nuvem Mi desligados e sobe RTSP + `camapi`.
```powershell
# empurra o hook + dá permissão (via telnet)
pwsh tools/push-file.ps1 -CameraIP <CAMERA_IP> -Local tools/post_init.sh -Remote /mnt/data/scripts/post_init.sh
pwsh tools/telnet-run.ps1 -CameraIP <CAMERA_IP> -Commands @('chmod +x /mnt/data/scripts/post_init.sh','sync')
```
O que o `post_init.sh` faz a cada boot: mantém os **daemons miio_* da nuvem** desligados, ativa
`rtsp-server`/`framegrabber`/`camapi`, tira o logo “MI” do OSD, ajusta o buffer TCP do live555, e
acerta o relógio via header HTTP `Date` (sem NTP/WAN). Reinicie e confirme que a câmera transmite
e nunca alcança a nuvem.

## 8. Subir o `camapi` & stream pro homelab
```powershell
pwsh tools/deploy-camapi.ps1 -CameraIP <CAMERA_IP>   # empurra o binário camapi + ativa o serviço
```
O `camapi` serve `http://<CAMERA_IP>:8080` (sync de relógio, modo noturno, PTZ, bitrate, status —
ver `camapi/README.md`). O vídeo é `rtsp://<CAMERA_IP>:8554/mainstream`.

Puxe pro seu servidor de mídia na LAN (**só uma conexão com a câmera** — o Wi‑Fi dela é fraco):
veja `overlay/` pros trechos de MediaMTX (`mediamtx-camxiaomi.yml`) ou go2rtc (`go2rtc-camxiaomi.yaml`),
e um overlay de logo opcional downstream. Arquitetura completa: `docs/camera-control-spec.md`.

## 9. Recuperação / desbrick
Se uma gravação der errado e o U-Boot não subir, regrave o **backup completo** do passo 3 direto
no chip SPI com um gravador externo:
```bash
# clip CH341A, ou flashrom + RP2040 serprog (grave tools/serprog_waveshare_rp2040_zero.uf2)
flashrom -p <programador> -w backup/flash-full-AAAAMMDD-HHMMSS.bin
```
É por isso que o passo 3 é inegociável: com o backup, brick sempre tem volta.

---
### Créditos / trabalho anterior
Os hacks da comunidade pro SigmaStar IPC009/IPC019 embasaram isto. Aqui vai só o nosso código e
uma receita; siga os repos deles pro ecossistema maior (firmwares com telnet, ONVIF, PTZ `motord`).
