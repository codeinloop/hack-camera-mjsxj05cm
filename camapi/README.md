# camapi — API HTTP da câmera camcam

Roda **na câmera** (Xiaomi MJSXJ05CM, SigmaStar SSC323, ARMv7, 40 MB de RAM) e substitui o
telnet para o app de gerenciamento. Binário estático de ~620 KB, ~600 KB de RAM, CPU zero parado.

Status do projeto: **instalada de vez** (fases 1–3): serviço perp na câmera, sobe sozinha no boot
(reboot testado). Falta a fase 4: o app trocar o telnet pela API.

## Contrato v1

Base: `http://<CAMERA_IP>:8080`. Respostas sempre JSON; corpo das requisições em JSON (máx. 4 KB).

| Método | Rota | Corpo | Resposta |
|---|---|---|---|
| GET | `/v1/health` (sem chave) | — | `{"ok":true}` |
| GET | `/v1/status` | — | tudo de uma vez, ver abaixo |
| GET | `/v1/ptz` | — | `{"motord":true,"calibrating":false,"h":4,"v":-20,"limits":{"h":260,"v":45}}` |
| POST | `/v1/ptz/move` | `{"pan":-10,"tilt":5}` (relativo; um dos dois basta) | resultado do movimento |
| POST | `/v1/ptz/goto` | `{"h":120,"v":-20}` (absoluto; eixo omitido fica onde está) | resultado do movimento |
| POST | `/v1/ptz/calibrate` | — | `202 {"calibrating":true,"eta_s":35}` |
| POST | `/v1/ptz/start` | — | `202 {"started":true,"calibrating":true,...}` ou `200 {"started":false,"running":true}` |
| GET | `/v1/night` | — | `{"mode":"auto"}` |
| PUT | `/v1/night` | `{"mode":"auto"\|"day"\|"night"}` | `{"mode":"night"}` (relido da nvram) |
| POST | `/v1/clock/sync` | vazio = pega a hora do homelab/roteador; `{"utc":1796763974}` = usa essa | `{"local":"2026-12-08 18:06:12","source":"<HOMELAB_IP>:8889","adjust_s":0}` |

**Resultado de movimento:** `{"h":49,"v":45,"clamped":true,"confirmed":true,"elapsed_ms":1404}`.
A resposta só chega quando o motor **terminou** de andar (o motord grava a posição no fim).
- `h`/`v`: posição final em unidades do motor. Centro = 0 0; pan −260..260 (~0,69° por unidade),
  tilt −45..45. Positivo = sentido "forward" do motord.
- `clamped`: o pedido passava do limite e parou no limite (a API corta; nunca manda o motord além).
- `confirmed`: `false` se o motord não terminou no prazo (base 1 s + 45 ms por unidade).
- Velocidade medida: ~21 ms por unidade (100 de pan ≈ 2,2 s; 10 de tilt ≈ 0,4 s).
- Pan e tilt vão um depois do outro (pan primeiro).

**Erros do PTZ:** `409 ptz_busy` (já tem um comando andando — um por vez; tente de novo),
`409 ptz_calibrating` (motord calibrando, ~35–40 s depois de `start`/`calibrate`),
`503 motord_not_running` (use `/v1/ptz/start`), `503 motord_missing` (binário no SD não achado),
`503 position_unknown`. Validação: `400 bad_request` com `detail` (ex.: pan fora de ±520, tilt fora
de ±90, mode inválido, utc antes de 2025); `413 body_too_large`; `502 clock_sync_failed`.

**Nunca mande comando ao motord por fora (telnet, `echo > /var/run/event`) com a API em uso:** se
chegar um comando com o motor andando, o driver recusa e o **motord morre** (visto nos testes).
A API garante um comando por vez; dois caminhos ao mesmo tempo não.

**Relógio:** a API acerta o relógio sozinha 30 s depois de subir e depois 1×/dia (fonte: header
HTTP `Date` do MediaMTX <HOMELAB_IP>:8889, depois do roteador). `adjust_s` = quanto o relógio andou.

**Chave:** header `Authorization: Bearer <chave>`. Sem chave ou errada → `401 {"error":"unauthorized"}`,
depois de 1 s de espera (não trava as outras requisições). Rota inexistente → `404 {"error":"not_found"}`;
método errado → `405 {"error":"method_not_allowed"}`. A chave vai em HTTP puro: serve para a LAN, e
deve ficar só no backend do app, nunca no navegador.

**`GET /v1/status`** — cada campo que não der para ler vem `null` (o resto continua):

```json
{
  "camapi":  { "version": "0.1.0", "uptime_s": 14, "rss_kb": 620 },
  "system":  { "temp_c": 78, "mem_avail_kb": 15468, "mem_total_kb": 40724, "uptime_s": 105607.28, "cpu_busy_pct": 34.4 },
  "video":   { "main": { "fps": 19.95, "kbps": 326 }, "sub": { "fps": 19.95, "kbps": 36 },
               "rtsp_clients": 1, "rtsp_sendq_bytes": 0 },
  "wifi":    { "bitrate_mbps": 6.5, "signal_dbm": -40, "noise_dbm": -71 },
  "ptz":     { "motord": true, "calibrating": false, "h": 4, "v": -20 },
  "night_mode": "auto",
  "sd_mounted": true,
  "clock":   { "local": "2026-12-08 17:48:27", "synced": true,
               "last_sync": { "source": "<HOMELAB_IP>:8889", "adjust_s": 1, "ago_s": 120 } }
}
```

| Campo | De onde vem | Observação |
|---|---|---|
| `system.temp_c` | `/sys/devices/virtual/mstar/msys/TEMP_R` | ~74–79 °C é o normal desta câmera |
| `system.cpu_busy_pct` | `/proc/stat`, amostra a cada 5 s | `null` nos primeiros 5 s |
| `video.main/sub` | `/proc/mi_modules/mi_venc/mi_venc0` (canais 1 e 2) | fps e kbps do último segundo |
| `video.rtsp_clients` | `/proc/net/tcp`, porta 8554 ESTABLISHED | o normal é **1** (só o MediaMTX) |
| `video.rtsp_sendq_bytes` | idem, fila de envio | alto e subindo = Wi-Fi não está dando conta |
| `wifi.bitrate_mbps` | ioctl SIOCGIWRATE (o mesmo do `iwconfig`) | varia a cada segundo |
| `wifi.signal_dbm/noise_dbm` | `/proc/net/wireless` | |
| `ptz.motord` | `/proc/*/comm` | o motor só anda com o motord rodando |
| `ptz.calibrating` | idade do processo motord / último `calibrate` | `true` por ~40 s |
| `ptz.h/v` | `/var/run/position` | centro = 0 0; pan ±260, tilt ±45 |
| `night_mode` | `mortoxc get nvram default night_mode` | `auto` / `day` / `night` |
| `clock.local` | relógio do sistema, já com o fuso errado da câmera descontado | é a hora do OSD |
| `clock.synced` | ano ≥ 2025 | `false` = relógio não acertado depois do boot |
| `clock.last_sync` | último acerto feito pela API | `{source, adjust_s, ago_s}` ou `null` |

## Build e testes

Precisa do Rust com o alvo da câmera: `rustup target add armv7-unknown-linux-musleabihf`.
Não precisa de gcc de ARM: o `.cargo/config.toml` usa o `rust-lld` que vem com o Rust.

```sh
cargo test            # testes dos parsers (amostras reais da câmera), roda no PC
cargo clippy --target armv7-unknown-linux-musleabihf
cargo cam             # build de release pra câmera
# -> target/armv7-unknown-linux-musleabihf/release/camapi
```

Atenção: `cargo bloat` reconstrói o binário **sem strip** no mesmo lugar (3,4 MB). Rode `cargo cam`
de novo antes de mandar pra câmera.

## Instalação na câmera

| O quê | Onde |
|---|---|
| binário | `/mnt/data/bin/camapi` (o anterior fica em `/mnt/sdcard/backup/camapi.prev`) |
| chave | `/mnt/data/etc/camapi.key` (600). No PC: `camapi\camapi.key` (fora do git; **nunca** mostrar) |
| serviço | `/mnt/data/etc/perp/camapi/rc.main` (cópia: `perp/rc.main`). O perp reinicia se cair (até 3×/min) |
| ativação no boot | linha `chmod +t ... /etc/perp/camapi` do `tools/post_init.sh` (o S50perp tira o sticky bit no boot) |
| log | syslog (`/var/log/messages`, aparado pelo logtrim), via `sissylog` do perp. Chave inválida: no máx. 1 linha a cada 10 s |

Atualizar (build + backup + troca atômica + reinício pelo perp + confere `/v1/health`):

```powershell
..\tools\deploy-camapi.ps1
```

Primeira instalação (já feita em 2026-12-08): `..\tools\deploy-camapi.ps1 -InstallKey -InstallService`.
Trocar a chave: gravar a nova em `camapi\camapi.key`, apagar `/mnt/data/etc/camapi.key` na câmera,
rodar `-InstallKey` e reiniciar (`kill $(pidof camapi)`; o perp sobe de novo). Atualizar o backend do app: regravar o secret selado da chave no repositório interno de infra e
reiniciar o deployment correspondente (passo a passo no README interno desse repo).

Rodar à mão para teste (outra porta, outra chave): `camapi --listen 0.0.0.0:8081 --key-file /tmp/teste.key`.
A chave precisa ter 32+ caracteres; sem ela o camapi não sobe (sai com código 2).

## Peso na câmera (medido em 2026-12-08)

CPU em ms por requisição, lida de `/proc/<pid>/stat` (ticks do camapi e dos filhos) com 100 chamadas por rota:

| Situação | CPU | Observação |
|---|---|---|
| ociosa | 0,02% | RSS ~0,7 MB de 40 MB; 12 threads dormindo |
| `/v1/status` 1×/s | 0,75% | 9 ms de CPU e ~50 ms de resposta por chamada |
| rajada: 4 clientes sem pausa | 25% (34 req/s) | o vídeo seguiu em 19,95 fps |
| status antigo por shell (referência) | 75 ms/consulta | 8× mais, sem contar o login do telnet |
| flash (`/mnt/data`) | ~390 KB | sobram ~1,7 MB; em execução não grava na flash (log vai pra RAM) |

Duas economias vieram dessa medição:
- o PID do motord fica guardado (`procs::PidCache`): varrer o `/proc` custava 13 ms por chamada;
- o modo noturno do status vem de uma leitura de até 60 s (`night::cached`): o `mortoxc` custa
  10 ms por chamada. `GET /v1/night` sempre lê na hora, e o `PUT` atualiza a leitura guardada.

Recomendação para o app: consultar o status a cada 2–5 s (abaixo de 0,5% de CPU).

## Como o motord se comporta (medido em 2026-12-08)

- Grava `/var/run/status` assim que aceita o comando e `/var/run/position` só **no fim** do movimento.
- Movimento que não faria nada (já no limite): não grava nada.
- Comando chegando com o motor andando: o driver PWM loga `cannot enable/disable group 1 again`
  e o motord morre. Por isso a API espera o `position` ser regravado antes de liberar o próximo.
- Ao subir, calibra (~35 s, vai até os batentes) e volta para a posição do arquivo `position`.
- O comando `calibrate` deixa a posição interna igual à do arquivo (a API continua coerente).
- Precisa rodar com a pasta atual em `/var/run` (ele ignora argumentos e usa o `event` da pasta atual).
