#!/bin/sh
# camcam: RAM-only log trim. Replaces the factory log2tf.sh cron job, which
# copied logs + diagnosis.txt to the microSD every minute (SD wear).
# /var/log lives in RAM (tmpfs); keep /var/log/messages bounded so it can't
# eat the camera's ~40 MB of RAM. Nothing is written to the SD card.
F=/var/log/messages
[ -f "$F" ] || exit 0
S=$(du -k "$F" | cut -f1)
if [ "$S" -ge 100 ]; then
    T=/tmp/.msgtrim.$$
    tail -c 51200 "$F" > "$T" && cat "$T" > "$F"
    rm -f "$T"
fi
