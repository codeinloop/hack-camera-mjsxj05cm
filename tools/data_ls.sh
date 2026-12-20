#!/bin/bash
# List the DATA tree (names/sizes only) and show only stock scripts; never cat config/nvram/wifi files.
cd ~/camcam-data/fs
find . -type f -printf '%10s %p\n' | grep -vE '/(sound|font|data/font)/' | sort -k2 | head -150
echo "== symlinks"; find . -type l -printf '%p -> %l\n' | head -20
echo "== network_governor.sh"; f=$(find . -name network_governor.sh | head -1); echo "$f"; [ -n "$f" ] && cat "$f"
echo "== crontab"; [ -f etc/crontab ] && cat etc/crontab
