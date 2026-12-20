# Overlay CodeInLoop no stream da câmera

Branding da câmera Xiaomi de-cloud. A logo "MI" da Xiaomi foi **removida do firmware**
(slot do OSD preenchido com transparente — ver `docs/camera-control-spec.md` §6). A logo
CodeInLoop é aplicada **downstream**, no re-encode que o homelab já faz pro WebRTC.

Por quê downstream e não no firmware: o slot de logo embutido é só **48×12 px** num formato
*swizzled* do hardware SigmaStar (bitmap vira listras). Pequeno e indecifrável demais. O
overlay downstream dá a logo em resolução cheia, nítida, sem risco de firmware.

## Arquivos
| Arquivo | O que é |
|---------|---------|
| `codeinloop_overlay.png` | **o asset** (320×110): painel branco translúcido + wordmark. Copiar pro homelab. |
| `codeinloop-src.png.webp` | wordmark fonte (pra regenerar o asset) |
| `build_overlay.py` | gera `codeinloop_overlay.png` a partir do wordmark (Pillow) |
| `mediamtx-camxiaomi.yml` | **Opção A (APLICADA no LXC/CT do homelab em 2026-12-08)** — trecho do `mediamtx.yml` (`runOnDemand`) |
| `go2rtc-camxiaomi.yaml` | **Opção B** — trecho pro `go2rtc.yaml` (`exec:`) |
| `overlay-service.sh` + `overlay.service` | **Opção C** — ffmpeg standalone + unit systemd |

## Regra: uma conexão só com a câmera
O Wi-Fi da câmera sobe só ~3 Mbps em alguns momentos e o servidor RTSP dela (live555)
perde pacote quando a saída engasga. Por isso **só o path/stream `camxiaomi` conecta na
câmera**; o ffmpeg do logo (e qualquer outro consumidor) lê do `camxiaomi` **local** no
homelab. As 3 opções abaixo já estão assim.

## Deploy (homelab <HOMELAB_IP>) — escolha UMA opção
```sh
# 1. copiar o asset
scp codeinloop_overlay.png root@<HOMELAB_IP>:/opt/camxiaomi/

# 2a. (Opção A) colar o bloco de mediamtx-camxiaomi.yml no mediamtx.yml e reiniciar o MediaMTX
# 2b. (Opção B) colar o bloco de go2rtc-camxiaomi.yaml no go2rtc.yaml e reiniciar o go2rtc
# 2c. (Opção C) systemd:
scp overlay-service.sh overlay.service root@<HOMELAB_IP>:/opt/camxiaomi/
ssh root@<HOMELAB_IP> 'chmod +x /opt/camxiaomi/overlay-service.sh &&
  cp /opt/camxiaomi/overlay.service /etc/systemd/system/ &&
  systemctl daemon-reload && systemctl enable --now overlay'
```

O app consome o path **`camxiaomi_logo`** (com logo):
- WebRTC: `http://<HOMELAB_IP>:8889/camxiaomi_logo/`
- RTSP:   `rtsp://<HOMELAB_IP>:8554/camxiaomi_logo`

## Posição / regenerar
- Canto: `overlay=W-w-24:24` (sup-direito, padrão). Inf-direito: `overlay=W-w-24:H-h-24`.
- Mudar tamanho/opacidade: editar `scale`/alpha em `build_overlay.py` e rodar
  `python build_overlay.py` (precisa Pillow).

## Alternativa sem CPU (overlay no player)
Se preferir não re-encodar, a logo pode ser um `<img>` por CSS em cima do `<video>` WebRTC
no app. Só aparece no app (não em gravações), mas custo zero. Ver `docs/camera-control-spec.md` §6.2 Opção C.
