#!/bin/sh
# camcam boot hook (via S60service): de-cloud + RTSP + de-brand(MI) + relogio.
# /mnt/data (jffs2) persiste. Roda todo boot.
sleep 15

# --- de-cloud: mantem servicos de nuvem desativados, stream ativo ---
for s in miio_client miio_client_helper miio_cloud miio_agent miio_devicekit miio_nas miio_miss miio_ota miio_qrcode; do
  chmod -t /etc/perp/$s 2>/dev/null
done
# camapi (API HTTP da camera, porta 8080, 2026-12-08): servico perp, ativado aqui junto com o RTSP
# porque o S50perp tira o sticky bit de todos os servicos no boot.
chmod +t /etc/perp/framegrabber /etc/perp/rtsp-server /etc/perp/camapi 2>/dev/null
killall -HUP perpd 2>/dev/null

# --- de-brand: aponta o logo do OSD pro blank (remove "MI") ---
FONT=/mnt/data/data/font
if [ -f "$FONT/codeinloop_logo48.1555" ]; then
  ln -sf codeinloop_logo48.1555 "$FONT/logo48.1555"
  ln -sf codeinloop_logo16.1555 "$FONT/logo16.1555"
fi

# --- rede: buffer TCP maior pro rtspserver (2026-12-08) ---
# O live555 do rtspserver fixa SO_SNDBUF em 50 KB e DESCARTA o pacote RTP quando o
# buffer enche (RTPInterface::sendDataOverTCP) -> quadro perdido -> imagem trava ate
# o proximo I-frame. Com o padrao do kernel em 256 KB o live555 nao reduz o buffer
# (so "aumenta") e o autotuning segue ate 512 KB. Precisa vir ANTES do killall abaixo.
echo "4096 262144 524288" > /proc/sys/net/ipv4/tcp_wmem
echo 524288 > /proc/sys/net/core/wmem_max

# recarrega o encoder: pega o logo blank (o relogio corrige sozinho quando a hora chegar)
killall fetch_av framegrabber rtspserver 2>/dev/null

# --- PTZ: motord (2026-12-08) ---
# O motord IGNORA o argumento da linha de comando: abre (fopen "w") e observa o arquivo
# "event" da PASTA ATUAL e grava "position"/"status" ali. Por isso roda com cwd /var/run.
# Ao subir ele calibra (varre pan e tilt ate o batente) e volta pra ultima posicao, ou
# pro centro (0 0) se /var/run/position nao existe, que e o caso no boot.
# O binario mora no SD: espera ele aparecer. Nao sobe um segundo se ja estiver rodando.
(
  for i in $(seq 1 30); do
    [ -x /mnt/sdcard/hacks/motor-control/bin/motord ] && break
    sleep 2
  done
  pidof motord >/dev/null || { cd /var/run && exec /mnt/sdcard/hacks/motor-control/bin/motord; }
) </dev/null >/dev/null 2>&1 &

# --- relogio (sem NTP, WAN bloqueada): pega hora via header HTTP Date do homelab ---
# roda em background: espera a rede subir, tenta algumas fontes LAN, seta e sai.
(
  for i in $(seq 1 40); do
    ping -c1 -W2 <HOMELAB_IP> >/dev/null 2>&1 && break
    sleep 2
  done
  for URL in http://<HOMELAB_IP>:8889/ http://<GATEWAY>/; do
    H=$(curl -sI --connect-timeout 5 "$URL" 2>/dev/null | sed -n 's/^[Dd]ate: *//p' | tr -d '\r')
    [ -n "$H" ] || continue
    S=$(echo "$H" | sed 's/ GMT//')
    E=$(date -u -D "%a, %d %b %Y %H:%M:%S" -d "$S" +%s 2>/dev/null)
    [ -n "$E" ] || continue
    L=$((E-10800))                       # America/Sao_Paulo = UTC-3 (sem horario de verao)
    STAMP=$(date -u -d @$L "+%m%d%H%M%Y.%S" 2>/dev/null)
    [ -n "$STAMP" ] && date "$STAMP" >/dev/null 2>&1 && break
  done
) &
