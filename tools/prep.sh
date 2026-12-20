#!/bin/bash
# 1) jefferson in a venv, extract DATA (JFFS2) into WSL home (contains secrets: never print config files)
# 2) download + verify busybox source in its own empty dir
set -u
python3 -m venv ~/venv-jeff >/dev/null && ~/venv-jeff/bin/pip install -q jefferson >/tmp/pip.log 2>&1; echo "pip rc=$?"; tail -2 /tmp/pip.log
D=~/camcam-data; rm -rf "$D"; mkdir -p "$D"
~/venv-jeff/bin/jefferson -d "$D/fs" $REPO/backup/parts/data.bin >"$D/jeff.log" 2>&1; echo "jefferson rc=$? files=$(find "$D/fs" 2>/dev/null | wc -l)"; tail -2 "$D/jeff.log"
B=~/bb-src; rm -rf "$B"; mkdir -p "$B"; cd "$B"
V=1.36.1
curl -fsSLO https://busybox.net/downloads/busybox-$V.tar.bz2 && curl -fsSLO https://busybox.net/downloads/busybox-$V.tar.bz2.sha256
echo "expected: $(cat busybox-$V.tar.bz2.sha256)"; sha256sum -c busybox-$V.tar.bz2.sha256
