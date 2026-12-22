export PATH=/usr/bin HOME=/run/home XDG_RUNTIME_DIR=/run/user
mount -t tmpfs t /run; mkdir -p /run/home /run/user /run/dbus /dev/shm; mount -t tmpfs s /dev/shm
for f in /etc/alsa/conf.d/*; do ln -sf /usr/share/alsa/alsa.conf.d/${f##*/} $f; done
for m in snd-hda-intel snd-hda-codec-generic snd-hda-codec virtio_snd snd_intel8x0 xhci_pci snd_usb_audio; do modprobe $m; done; sleep 2
/usr/lib/systemd/systemd-udevd --daemon; udevadm trigger; udevadm settle; sleep 2
for a in $(cat /proc/cmdline); do case $a in MODE=*|LAT=*|PROBE=*|BURN=*|FB=*) export "$a";; esac; done
cat /proc/asound/cards
if [ "$MODE" = raw ]; then amixer -c0 sset Master 100% unmute | tail -1; aplay -D hw:0,0 --buffer-size=8192 --period-size=1024 /g/tone.wav
else
export DBUS_SESSION_BUS_ADDRESS=unix:path=/run/dbus/s; dbus-daemon --session --address=$DBUS_SESSION_BUS_ADDRESS --fork --nopidfile
pipewire & sleep 2; wireplumber > /run/wp.log 2>&1 & sleep 6
wpctl status | sed -n 1,20p; tail -5 /run/wp.log; wpctl set-volume @DEFAULT_AUDIO_SINK@ 1.0
pw-dump | grep -E 'api.alsa.(period|head)|vm.name'
(sleep 6; pw-top -b -n 2 | tail -6) &
[ -n "$FB" ] && { modprobe virtio-gpu; sleep 1; ls -la /dev/fb0 /dev/dri; (while :; do head -c 4096000 /dev/zero > /dev/fb0; head -c 4096000 /dev/fb0 > /dev/null; done) 2>/dev/null & }; for i in $(seq ${BURN:-0}); do (while :; do :; done) & done; if [ -n "$PROBE" ]; then RUST_LOG=debug /g/probe 20; else pw-cat -p --latency ${LAT:-512} /g/tone.wav; fi
fi
echo o > /proc/sysrq-trigger; sleep 5
