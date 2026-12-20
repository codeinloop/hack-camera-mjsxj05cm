#!/bin/bash
# Run as root in WSL. Builds the user's own 4.3.9_0445 rootfs + telnetd + post_init hooks.
# Changes vs stock: /usr/bin/bbx (static busybox), /bin/telnetd -> ../usr/bin/bbx, S60service hooks. Nothing else.
set -eu
U=$HOME
SRC=$REPO/backup/parts/rootfs.bin
OUTW=$REPO/build
PART_SIZE=$((0x760000))
W=/root/rootfs-work; rm -rf $W; mkdir -p $W; cd $W
command -v qemu-arm >/dev/null || DEBIAN_FRONTEND=noninteractive apt-get install -y -qq qemu-user >/dev/null 2>&1
echo "== qemu test of our busybox"
qemu-arm $U/camcam-out/busybox-armv7-static --list | grep -xE 'telnetd|login|wget|nc|vi' | tr '\n' ' '; echo
unsquashfs -q -n -d orig $SRC >/dev/null 2>&1 || true
unsquashfs -q -n -d new  $SRC >/dev/null 2>&1 || true
ls -l orig/dev/console | awk '{print "dev/console:", $1, $5, $6}'
echo "== devpts / PATH in init"; grep -rn 'devpts' new/etc/fstab new/etc/init.d/S00init new/etc/inittab 2>/dev/null | head -3; grep -n 'PATH' new/etc/init.d/rcS new/etc/profile 2>/dev/null | head -3
install -m 0755 -o 0 -g 0 $U/camcam-out/busybox-armv7-static new/usr/bin/bbx
ln -s ../usr/bin/bbx new/bin/telnetd
python3 - new/etc/init.d/S60service <<'PY'
import sys
p = sys.argv[1]; s = open(p).read()
anchor = "\trunlevel -s $rl\n"
assert s.count(anchor) == 1, "anchor not found"
hook = anchor + (
"\t# camcam: LAN telnet + local post-init hooks (added to stock 4.3.9_0445)\n"
"\t/bin/telnetd\n"
"\tfor CUSTOM_POST_INIT in /mnt/data/scripts/post_init.sh /mnt/sdcard/scripts/post_init.sh; do\n"
"\t\t[ -x \"$CUSTOM_POST_INIT\" ] && \"$CUSTOM_POST_INIT\" &\n"
"\tdone\n")
open(p, "w").write(s.replace(anchor, hook))
PY
echo "== diff orig -> new"; diff -rq --no-dereference orig new || true; diff -u orig/etc/init.d/S60service new/etc/init.d/S60service || true
mkdir -p $OUTW
IMG=$OUTW/rootfs-0445-telnet.bin
rm -f $IMG
mksquashfs new $IMG -comp xz -b 131072 -noappend -quiet >/dev/null
SZ=$(stat -c %s $IMG); printf 'image %d bytes (0x%x), partition 0x%x, free %d\n' $SZ $SZ $PART_SIZE $((PART_SIZE-SZ))
[ $SZ -le $PART_SIZE ] || { echo "TOO BIG"; exit 1; }
echo "== verify: re-extract and diff against new"; rm -rf chk; unsquashfs -q -n -d chk $IMG >/dev/null 2>&1 || true; diff -rq --no-dereference new chk && echo "roundtrip identical"
echo "== stock partition tail after squashfs is 0xFF?"; python3 - $SRC <<'PY'
import sys; d=open(sys.argv[1],'rb').read(); used=5751862; pad=(used+4095)//4096*4096
print("bytes after 4K-rounded image all 0xFF:", set(d[pad:])=={0xff}, "| first non-FF from end of data:", pad)
PY
sha256sum $IMG | sed "s#$OUTW/##" | tee $IMG.sha256
python3 -c "import zlib,sys;d=open('$IMG','rb').read();print('crc32 (U-Boot):', format(zlib.crc32(d)&0xffffffff,'08x'), 'size hex:', hex(len(d)))"
