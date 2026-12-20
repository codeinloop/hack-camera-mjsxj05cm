#!/bin/bash
# Static ARMv7 busybox (full applet set incl. telnetd) from the verified busybox.net tarball.
set -eu
cd ~/bb-src
rm -rf busybox-1.36.1; tar xjf busybox-1.36.1.tar.bz2; cd busybox-1.36.1
export ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf-
make defconfig >/dev/null
set_cfg() { sed -i "/^# $1 is not set\$/d; /^$1=/d" .config; echo "$1=$2" >> .config; }
set_cfg CONFIG_STATIC y
set_cfg CONFIG_USE_BB_PWD_GRP y      # no glibc NSS at runtime (camera has uClibc)
set_cfg CONFIG_USE_BB_SHADOW y
set_cfg CONFIG_TELNETD y
set_cfg CONFIG_FEATURE_TELNETD_STANDALONE y
sed -i '/^CONFIG_TC=/d; /^CONFIG_FEATURE_TC_INGRESS=/d' .config; echo '# CONFIG_TC is not set' >> .config   # tc.c breaks with new kernel headers
yes '' | make oldconfig >/dev/null 2>&1
make -j"$(nproc)" >/tmp/bb-build.log 2>&1 || { tail -30 /tmp/bb-build.log; exit 1; }
arm-linux-gnueabihf-strip busybox
file busybox; ls -l busybox | awk '{print "size", $5}'
grep -E '^CONFIG_(STATIC|TELNETD|USE_BB_PWD_GRP|USE_BB_SHADOW)=' .config
mkdir -p ~/camcam-out; cp busybox ~/camcam-out/busybox-armv7-static; sha256sum ~/camcam-out/busybox-armv7-static
