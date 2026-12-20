#!/bin/sh
# camcam — overlay CodeInLoop no stream da câmera Xiaomi (de-cloud).
# Lê o path cru `camxiaomi` do MediaMTX LOCAL, queima a logo CodeInLoop e republica
# no MediaMTX como `camxiaomi_logo`. Rodar no homelab (<HOMELAB_IP>). Requer ffmpeg.
#
# REGRA: não aponte SRC_RTSP pra câmera. Só o path `camxiaomi` do MediaMTX conecta
# nela (source: rtsp://<CAMERA_IP>:8554/mainstream, sourceOnDemand: no); a câmera
# aguenta bem UMA conexão.
#
#   ./overlay-service.sh         # usa os defaults abaixo
# ou via systemd (ver overlay.service).

set -eu

SRC_RTSP="${SRC_RTSP:-rtsp://localhost:8554/camxiaomi}"
LOGO="${LOGO:-/opt/camxiaomi/codeinloop_overlay.png}"
OUT_RTSP="${OUT_RTSP:-rtsp://localhost:8554/camxiaomi_logo}"
POS="${POS:-W-w-24:24}"        # sup-direito. inf-direito: W-w-24:H-h-24
BITRATE="${BITRATE:-3M}"

# -flags -output_corrupt: descarta os quadros cinzas ao entrar no meio do GOP.
# -rtsp_transport tcp na saída: publicar via UDP perde pacote no MediaMTX.
exec ffmpeg -nostdin -flags -output_corrupt -rtsp_transport tcp -i "$SRC_RTSP" \
  -i "$LOGO" \
  -filter_complex "[0:v][1:v]overlay=${POS}" \
  -c:v libx264 -preset veryfast -tune zerolatency -b:v "$BITRATE" -g 30 \
  -an -rtsp_transport tcp -f rtsp "$OUT_RTSP"
