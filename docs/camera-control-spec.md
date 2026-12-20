# Câmera Xiaomi MJSXJ05CM — Especificação de Controle & Integração

> Documento de referência para construir um app de gerência **próprio** (CodeInLoop)
> para a câmera já "de-clouded". Cobre requisitos + como falar com cada parte do hardware.
> Última atualização: 2026-12-06.
>
> ℹ️ Doc de referência. IPs e caminhos reais foram trocados por placeholders (`<CAMERA_IP>`, `<HOMELAB_IP>`, `<GATEWAY>`, `<LAN_SUBNET>`).

---

## 1. Visão geral

Câmera Xiaomi **MJSXJ05CM** (id interno `chuangmi.camera.ipc019`), SoC **SigmaStar SSC323**,
ARMv7 uClibc, ~40 MB RAM, kernel 4.9.84. Já foi **removida da nuvem Xiaomi** (binários de
telemetria deletados, WAN bloqueada no roteador) e **streama só pro homelab**.

```
  CÂMERA (<CAMERA_IP>)                         HOMELAB                    APP (você)
 ┌───────────────────────────┐          ┌──────────────────────┐      ┌──────────────┐
 │ fetch_av  (encoder HEVC)  │          │  MediaMTX            │      │  Frontend     │
 │   │  +OSD (logo+relógio)  │  RTSP    │  <HOMELAB_IP>        │ WebRTC│  (vídeo +     │
 │   ▼                       │  8554    │  (puxa o stream)    │──────▶│   controles)  │
 │ framegrabber ─▶ FIFO ─▶ rtspserver ──┼─▶ /camxiaomi        │      │              │
 │                           │          │                      │      │  Backend      │
 │ motord   (PTZ)  ◀─────────┼──────────┼──────── telnet ──────┼─────▶│  (REST→shell) │
 │ mortoxc  (night/config)   │          └──────────────────────┘      └──────────────┘
 │ miio_algo (visão noturna) │
 └───────────────────────────┘
```

**Princípio de arquitetura:** o app **nunca** fala com a nuvem Xiaomi. Vídeo vem do
**MediaMTX** (não bata direto na câmera — ela aguenta 1 puxador). Controle (PTZ, noite)
vai por um **backend leve no homelab** que traduz REST→comando de shell via telnet.

---

## 2. Acesso ao dispositivo

| Item | Valor |
|------|-------|
| IP da câmera | `<CAMERA_IP>` (reserva fixa de DHCP no roteador) |
| Sub-rede câmera | `<LAN_SUBNET>` |
| Homelab / MediaMTX | `<HOMELAB_IP>` (roteável da câmera) |
| Shell | **telnet** porta `23`, usuário `root`, **sem senha** |
| WAN | **bloqueada** no roteador (câmera não alcança a internet) |

**Rodar um comando** = abrir telnet, logar como `root` (enter na senha) e mandar a linha.
No projeto existe um helper: `tools/telnet-run.ps1 -CameraIP <CAMERA_IP> -Commands @('...')`.

> 🔒 **Segurança:** telnet é texto puro e root sem senha. Está OK numa LAN confiável, mas
> para um app "de verdade" considere instalar **dropbear (SSH)** com chave e trocar o telnet.
> O backend deve ser o único a ter esse acesso; o frontend nunca fala shell direto.

---

## 3. Vídeo (streaming)

**Pipeline na câmera (já rodando, persistente):**
`fetch_av` (dono do encoder HEVC do hardware) → `framegrabber` (faz o tap do encoder) →
FIFO `/var/run/rtsp_mainstream` → `rtspserver` (live555).

| Item | Valor |
|------|-------|
| RTSP na câmera | `rtsp://<CAMERA_IP>:8554/mainstream` |
| Codec | **H.265 / HEVC Main** |
| Mainstream (canal 0) | 1920×1088, 25 fps, yuv420p |
| Substream (canal 1) | 640×384 (disponível no hardware; hoje só o mainstream está publicado) |

**O app consome do MediaMTX (`<HOMELAB_IP>`), não da câmera.** Endpoints típicos do MediaMTX
para o path `camxiaomi` (confirmar no `mediamtx.yml`):

| Protocolo | URL |
|-----------|-----|
| WebRTC (WHEP) — melhor p/ web, baixa latência | `http://<HOMELAB_IP>:8889/camxiaomi` |
| RTSP | `rtsp://<HOMELAB_IP>:8554/camxiaomi` |
| HLS | `http://<HOMELAB_IP>:8888/camxiaomi/index.m3u8` |

Player recomendado no frontend: **WebRTC** (menor latência, ~0.5s). HLS como fallback.

---

## 4. PTZ — controle do motor (pan/tilt)

**Hardware:** motor de passo, eixo H (pan) + eixo V (tilt), acionado pela lib
`libdevice_kit.so` (`motor_h_move`, `motor_v_move`, `motor_h_dir_set`, etc).
GPIOs exportadas: 14, 15, 77, 78, 79, 81.

**Interface: `motord`** (binário do hack, sem telemetria), em
`/mnt/sdcard/hacks/motor-control/bin/motord`. Conferido no disassembly em 2026-12-08:
- **ignora o argumento da linha de comando**: abre (`fopen "w"`) e observa via `inotify` o
  arquivo `event` da **pasta atual**, e grava `position` (`H V`) e `status` (`0` normal,
  `1` cortado no limite) na mesma pasta. Tem que rodar com cwd `/var/run`;
- ao subir, **calibra** (pan 530 e tilt 94 unidades até o batente, zera em H +260 / V +45,
  ~35 s sem aceitar comandos) e volta pra última posição de `position`, ou pro centro `0 0`;
- coordenadas relativas ao centro: H −260..+260, V −45..+45, com corte nesses limites.

**Como iniciar:** `(cd /var/run && exec /mnt/sdcard/hacks/motor-control/bin/motord) </dev/null >/dev/null 2>&1 &`.
Desde 2026-12-08 o `post_init.sh` faz isso no boot (validado reiniciando o motord; falta um
reboot real).

**Vocabulário de comandos** (texto escrito em `/var/run/event`, com `>`):

| Comando | Efeito |
|---------|--------|
| `pan forward N`  | H += N (até +260) |
| `pan reverse N`  | H −= N (até −260) |
| `tilt forward N` | V += N (até +45) |
| `tilt reverse N` | V −= N (até −45) |
| `goto PH PV`     | **porcentagem**: H = −2,6 × PH, V = 0,45 × PV (pan invertido, **sem limite**: fora de ±100 passa do batente) |
| `calibrate`      | mesma calibração do início (força o batente) |
| `get-status`     | chama uma função da lib; não grava nada nos arquivos |

> **Conflito com `mortoxd`:** não acontece na prática. Os dois usam a mesma `libdevice_kit.so`,
> mas quem mandava o `mortoxd` mover era o `miio_devicekit`, removido com a nuvem. Testado ao
> vivo em 2026-12-08 (o app já move a câmera; `pan forward 1` / `pan reverse 1` → `26 4` → `25 4`).

**Status:** ✅ funcionando e subindo no boot pelo `post_init.sh` (2026-12-08).

---

## 5. Visão noturna (night mode / IR)

- `miio_algo` faz a troca **automática** dia/noite por luminância (visão computacional
  local, **sem telemetria**) e aciona o filtro IR-cut + LEDs IR.
- Override manual via nvram: `mortoxc set nvram default night_mode <valor>`
  - Mapeamento provável: `0` = auto, `1` = dia (IR off), `2` = noite (IR on) — ⚠️ **confirmar
    testando** (hoje a chave está vazia = auto).
- Ler estado atual: `mortoxc get nvram default night_mode`.

**Status:** ⏳ mapeamento dos valores **a confirmar** com teste ao vivo.

---

## 6. OSD / Branding — logo CodeInLoop no vídeo

### 6.1 O que investigamos no firmware (e por que NÃO usamos)
O OSD da câmera (logo + data/hora) é desenhado pelo `fetch_av`. Os arquivos de logo ficam
em `/mnt/data/data/font/` (`logo48.1555` = mainstream, `logo16.1555` = substream), formato
**ARGB1555 cru**. **Dimensões reais confirmadas: `logo48` = 48×12 px, `logo16` = 16×4 px**
(não 24×24 como se suspeitava).

❌ **Descartado.** Dois motivos:
1. **Formato embaralhado pelo hardware.** O OSD do SigmaStar SSC323 **não** lê o bitmap de
   forma linear (nem row-major nem column-major). Provas via probe ao vivo: um bitmap sólido
   em "L" vira **listras horizontais uniformes** na tela. É um layout *tiled/swizzled* do
   hardware — decifrá-lo exigiria mapear a permutação dos 576 px com ~10 probes de calibração,
   lutando contra a compressão HEVC.
2. **Tamanho inútil.** Mesmo decifrado, **48×12 px não renderiza "CodeInLoop" de forma
   legível** — caberia no máximo um monograma grosso de 2–3 letras.

✅ **Feito:** a logo "MI" da Xiaomi foi **removida** — o slot foi preenchido com bytes
uniformes transparentes (`0xCCCC`), que renderizam igual sob qualquer layout. A câmera agora
mostra só o **relógio correto**, sem marca da Xiaomi.
- Arquivos no slot: `/mnt/data/data/font/codeinloop_logo48.1555` e `codeinloop_logo16.1555`
  (tudo transparente). Originais `mi_logo48.1555`/`mi_logo16.1555` **preservados** pra rollback.

### 6.2 Branding adotado: overlay no stream (downstream)
A logo CodeInLoop entra **depois da câmera**, no re-encode que o homelab já faz (HEVC→H264 pro
WebRTC do browser), via filtro `overlay` do ffmpeg. Vantagens: resolução cheia, logo nítida e
fiel à marca, **zero risco de firmware**, e aparece em todos os consumidores + gravações.

**Asset:** `osd/codeinloop_overlay.png` (320×110, painel branco translúcido + wordmark).
Copiar pro homelab (ex.: `/opt/camxiaomi/codeinloop_overlay.png`).

**Opção A — MediaMTX `runOnInit`** (tudo no homelab, app consome `camxiaomi_logo`):
```yaml
# mediamtx.yml
paths:
  camxiaomi:                                   # ÚNICA conexão com a câmera (sem logo)
    source: rtsp://<CAMERA_IP>:8554/mainstream
    rtspTransport: tcp
    sourceOnDemand: yes
  camxiaomi_logo:                              # versão com logo (o app usa ESTE)
    runOnDemand: >
      ffmpeg -nostdin -loglevel warning -flags -output_corrupt -rtsp_transport tcp
      -i rtsp://localhost:$RTSP_PORT/camxiaomi
      -i /opt/camxiaomi/codeinloop_overlay.png
      -filter_complex "[0:v][1:v]overlay=W-w-24:24"
      -c:v libx264 -preset veryfast -tune zerolatency -b:v 3M -g 30
      -an -rtsp_transport tcp -f rtsp rtsp://localhost:$RTSP_PORT/camxiaomi_logo
    runOnDemandRestart: yes
    runOnDemandStartTimeout: 20s
```
**Aplicado em 2026-12-08** no LXC/CT do homelab (`/opt/mediamtx/mediamtx.yml`, backup
`mediamtx.yml.bak-20261208-logo`). Detalhes de cada flag em `overlay/mediamtx-camxiaomi.yml`.
**Regra (2026-12-08):** só o path `camxiaomi` conecta na câmera. O Wi-Fi dela sobe só
~3 Mbps em alguns momentos, então todo outro consumidor (ffmpeg do logo, gravação, app)
lê do `camxiaomi` local no homelab, nunca direto da câmera.
WebRTC final: `http://<HOMELAB_IP>:8889/camxiaomi_logo/`.

**Opção B — go2rtc** (se o pipeline for go2rtc): stream com source ffmpeg custom usando
`#raw=` pra injetar `-i overlay.png -filter_complex "[0:v][1:v]overlay=W-w-24:24"`.

**Opção C — overlay no player (CSS)**, custo zero: a logo é um `<img>` posicionado por CSS
em cima do `<video>` WebRTC. Só aparece no app (não nas gravações), mas não gasta CPU.

**Posição:** canto superior-direito (`overlay=W-w-24:24`) — o relógio da câmera fica no
superior-esquerdo. Inferior-direito: `overlay=W-w-24:H-h-24`.

> **Relógio/data:** continua desenhado pelo `fetch_av` (fonte `MI_LanTing_Light_Camera.ttf`).
> Mantido (útil). Sem NTP (WAN bloqueada) o relógio zera no boot → ver §7 persistência.

**Status:** ✅ logo MI removida; ✅ overlay CodeInLoop criado e validado no vídeo ao vivo;
⏳ falta aplicar a config de overlay no MediaMTX/go2rtc do homelab (deploy).

---

## 7. Requisitos do app (funcionais)

1. **Live view** — player de vídeo (WebRTC do MediaMTX).
2. **PTZ** — botões pan/tilt (segurar = mover; soltar = parar) + opcional **presets** (via `goto H V`).
3. **Visão noturna** — alternar Auto / Dia / Noite.
4. **Status** — online/offline, posição do motor, modo atual.
5. (Opcional) **Snapshot / gravação** — MediaMTX grava/gera JPEG; ou usar `miio_record` no SD.
6. (Opcional) **Eventos de movimento** — a câmera tem detecção (`/var/run/md_event`); dá pra
   expor como notificação.

## 8. Requisitos não-funcionais / restrições

- **Zero nuvem:** o app vive 100% na LAN; nunca chamar servidor Xiaomi. WAN já bloqueada.
- **Recursos da câmera:** ~40 MB RAM, jffs2 minúsculo (~2 MB livre). **Nada pesado na câmera** —
  o app roda no homelab/PC. Na câmera só comandos leves de shell.
- **Persistência de reboot:** sticky bit do perp **não** sobrevive ao boot (o `S50perp` faz
  `chmod -t *`). O que precisa subir no boot vai em **`/mnt/data/scripts/post_init.sh`**
  (nosso hook, roda via S60service). Hoje ele reativa `framegrabber`+`rtsp-server` e sobe o
  `motord` (com cwd `/var/run`).
- **Não quebrar o de-cloud:** não reabilitar serviços `miio_*` de nuvem; manter **auto-update OFF**
  (um OTA sobrescreve o rootfs patcheado).
- **Fragilidade do SD:** os binários do hack vivem no cartão SD removível (vfat, fica "sujo"
  em queda de energia → aviso `run fsck`). Risco baixo (só leitura), mas endurecer depois é opção.
- **Segurança:** telnet root texto puro. Para produção, trocar por SSH (dropbear) + auth no backend.

## 9. Arquitetura sugerida do app

```
 Frontend (web/mobile)                Backend (homelab, Node ou Python)        Câmera
 ────────────────────                 ─────────────────────────────────        ──────
  <video> WebRTC  ◀──────── MediaMTX <HOMELAB_IP> :8889 ◀───── RTSP 8554 ◀────── rtspserver
  Botões PTZ ─▶ REST/WS ─▶  POST /ptz   {pan:"forward",steps:10}  ─ telnet ─▶  echo >> /var/run/event
  Toggle noite ─▶          POST /night  {mode:"night"}            ─ telnet ─▶  mortoxc set ... night_mode 2
  Status     ─▶            GET  /status                           ─ telnet ─▶  cat /var/run/position / mortoxc get
```

- **Frontend:** player WebRTC (ex.: lib `whep` / `<video>` + WebRTC) + UI de controle.
- **Backend:** expõe REST/WebSocket limpo; mantém **uma** sessão telnet (ou pool) com a câmera;
  traduz cada endpoint em comando de shell. Faz rate-limit no PTZ e valida limites.
- **Por que o backend:** a câmera só fala shell; não dá pra expor telnet pro browser. O backend
  é a camada de tradução + segurança.

## 10. Referência rápida de comandos (na câmera, via telnet root)

```sh
# VÍDEO (já persistente; só diagnóstico)
perpls                                   # status dos serviços
netstat -tn | grep 8554                  # quem está puxando o RTSP

# PTZ (o motord roda em /var/run e le o arquivo event de la)
echo "pan forward 10"  > /var/run/event
echo "tilt reverse 5"  > /var/run/event
echo "goto 50 -20"     > /var/run/event   # % : H = -2,6 x 50, V = 0,45 x -20
echo "calibrate"       > /var/run/event

# VISÃO NOTURNA
mortoxc get nvram default night_mode     # ler
mortoxc set nvram default night_mode 2   # forçar noite (confirmar valor)

# OSD / LOGO
cd /mnt/data/data/font
ln -sf codeinloop_logo48.1555 logo48.1555   # aplicar
ln -sf mi_logo48.1555         logo48.1555   # rollback
killall -HUP perpd                           # reiniciar serviços p/ recarregar
```

## 11. Estado atual & pendências

**✅ Pronto e validado (sobrevive a reboot):**
- De-cloud permanente (binários de nuvem deletados).
- RTSP → MediaMTX (pull), WebRTC em `http://<HOMELAB_IP>:8889/camxiaomi/`.
- Telemetria zero (device + WAN block).

**⏳ Pendente (precisa de teste ao vivo / sua entrada):**
- PTZ: confirmar o `motord` subindo sozinho num reboot real.
- Night mode: confirmar mapeamento dos valores `0/1/2`.
- OSD: você manda a logo CodeInLoop (PNG) → eu converto p/ ARGB1555 e instalo.

## Apêndice — arquivos/estado na câmera

| Caminho | O que é |
|---------|---------|
| `/mnt/data/etc/perp/{framegrabber,rtsp-server}/rc.main` | serviços RTSP (nossos) |
| `/mnt/data/scripts/post_init.sh` | hook de boot (reativa RTSP) |
| `/mnt/data/config/rtsp.json` | `{"encodingType":"h265"}` |
| `/mnt/sdcard/hacks/` | binários: framegrabber, rtsp-server, motord |
| `/mnt/data/data/font/*.1555` | logos ARGB1555 do OSD |
| `/mnt/sdcard/backup/cloud-bins-20261206.tar` | backup dos binários de nuvem deletados |
| `network_governor.sh` (`.bak`) | `imi_check_ping` neutralizado |

*(O backup completo da flash de 16 MB fica **fora deste repositório**, guardado localmente. **Nunca publicar o dump:** ele contém chaves do dispositivo, SSID/senha do Wi-Fi, MAC e número de série.)*
