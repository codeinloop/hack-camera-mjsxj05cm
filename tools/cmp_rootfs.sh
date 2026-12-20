#!/bin/bash
# Extract both squashfs rootfs images inside WSL (keeps symlinks/modes) and diff them.
set -u
MINE=$REPO/backup/parts/rootfs.bin
TSUNG=$REPO/ref/tsunglung-05cm/rootfs_new.bin
W=~/camcam-rootfs
rm -rf "$W"; mkdir -p "$W"
for c in unsquashfs binwalk jefferson python3 pip3; do printf '%-11s %s\n' "$c" "$(command -v "$c" || echo -)"; done
echo "== superblock mine";  unsquashfs -s "$MINE"  | grep -Ei 'compression|block size|created|bytes_used|filesystem size|inodes|version'
echo "== superblock tsung"; unsquashfs -s "$TSUNG" | grep -Ei 'compression|block size|created|bytes_used|filesystem size|inodes|version'
unsquashfs -q -n -d "$W/mine"  "$MINE"  >"$W/mine.log"  2>&1; echo "mine rc=$?  files=$(find "$W/mine" | wc -l)"
unsquashfs -q -n -d "$W/tsung" "$TSUNG" >"$W/tsung.log" 2>&1; echo "tsung rc=$? files=$(find "$W/tsung" | wc -l)"
grep -v '^$' "$W/mine.log" | sort | uniq -c | sort -rn | head -5
echo "== diff -rq (no-dereference)"
diff -rq --no-dereference "$W/mine" "$W/tsung" | sed "s#$W/##g" | head -80
echo "== version files"
for d in mine tsung; do echo "-- $d"; for f in etc/os-release etc/version etc/*version* usr/app/version* etc/miio/version; do [ -f "$W/$d/$f" ] && { echo "$f:"; head -3 "$W/$d/$f"; }; done; done
