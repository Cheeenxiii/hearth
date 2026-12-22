#!/bin/bash
set -x
mkdir -p /g/ird/{bin,mods,proc,sys,dev}; cd /g
cp $OLDPWD/.github/sound-probe/{guest.sh,an.py} /g/; cp $OLDPWD/.github/sound-probe/init ird/; chmod +x ird/init; cp /usr/bin/busybox ird/bin/
V=$(ls /usr/lib/modules | head -1); cp /usr/lib/modules/$V/vmlinuz /g/
for m in virtio_pci 9pnet_virtio 9p overlay; do modprobe -S $V --show-depends $m | awk '/^insmod/{print $2}'; done | awk '!s[$0]++' | nl -w2 -nrz | while read n f; do zstd -dqf $f -o ird/mods/$n.ko; done
(cd ird; find . | cpio -o -H newc --quiet | gzip -1) > ird.gz
python3 - <<'P'
import wave,array
w=wave.open('/g/tone.wav','wb');w.setparams((2,2,48000,0,'NONE',''))
a=array.array('h')
for i in range(48000*20):
    v=9000 if (i*880//48000)%2 else 0
    a.extend((v,v))
w.writeframes(a.tobytes())
P
r() { # name append audio device
 timeout 60 qemu-system-x86_64 -M q35 -accel kvm -cpu host -smp 2 -m 2048 -display none -no-reboot -nodefaults \
 -kernel vmlinuz -initrd ird.gz -append "console=ttyS0 quiet panic=-1 $2" -serial file:/g/$1.log \
 -virtfs local,path=/,mount_tag=root,security_model=none,readonly=on,multidevs=remap \
 -audiodev wav,id=audio0,path=/g/$1.wav,out.frequency=48000,out.channels=1$3 $4 > $1.qemu 2>&1
}
H="-device ich9-intel-hda -device hda-output,audiodev=audio0"
{ r hda-raw MODE=raw "" "$H" & r hda-cat MODE=pw "" "$H" & wait
r hda-probe "MODE=pw PROBE=1" "" "$H" & r virtio-raw MODE=raw "" "-device virtio-sound-pci,audiodev=audio0,streams=1" & wait
r virtio-cat MODE=pw "" "-device virtio-sound-pci,audiodev=audio0,streams=1" & r virtio-probe "MODE=pw PROBE=1" "" "-device virtio-sound-pci,audiodev=audio0,streams=1" & wait
r usb-probe "MODE=pw PROBE=1" "" "-device qemu-xhci -device usb-audio,audiodev=audio0" & r ac97-probe "MODE=pw PROBE=1" "" "-device AC97,audiodev=audio0" & wait
r hda-fast "MODE=pw PROBE=1" ",timer-period=1000" "$H" & r hda-notimer "MODE=pw PROBE=1" "" "-device ich9-intel-hda -device hda-output,audiodev=audio0,use-timer=off" & wait; }
set +x
for w in *.wav; do [ $w = tone.wav ] && continue; echo "=== $w $(stat -c %s $w)"; python3 an.py $w; cat ${w%.wav}.qemu; grep -aE "PROBE|headroom\":|period-size\":|Audio .*alsa|hearth-emu$|pw-cat$|alsa_output|WARN" ${w%.wav}.log | tail -8; done 2>&1 | cut -c1-400
true
