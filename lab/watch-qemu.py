"""Records once a second what the main thread of QEMU and its virtual CPUs do, and takes the
stacks of all threads when one of them is stuck for a second, or the main thread busy."""
import glob
import json
import os
import re
import socket
import subprocess
import sys
import threading
import time

out = open(sys.argv[1], "w", buffering=1)
TICK = os.sysconf("SC_CLK_TCK")
KVM_RUN = "0xae80"
WAITING = ("poll", "kvm_vcpu_halt", "kvm_vcpu_block")


def read(path):
    try:
        with open(path) as file:
            return file.read()
    except OSError as error:
        return f"<{error.strerror}>\n"


def qemu():
    for path in glob.glob("/proc/[0-9]*/comm"):
        if read(path).startswith("qemu-system"):
            return int(path.split("/")[2])


def stack(pid, tid):
    return [line.split()[-1].split("+")[0] for line in read(f"/proc/{pid}/task/{tid}/stack").splitlines()]


def times(pid, tid):
    stat = read(f"/proc/{pid}/task/{tid}/stat")
    if ")" not in stat:
        return None
    rest = stat.rsplit(")", 1)[1].split()
    switches = sum(
        int(line.split()[1])
        for line in read(f"/proc/{pid}/task/{tid}/status").splitlines()
        if "ctxt_switches" in line
    )
    return rest[0], int(rest[36]), int(rest[11]), int(rest[12]), switches


def dump(pid, reasons):
    now = time.time()
    out.write(f"--- {now:.3f} {reasons}\n")
    for task in sorted(glob.glob(f"/proc/{pid}/task/*"), key=lambda t: int(t.rsplit("/", 1)[1])):
        tid = task.rsplit("/", 1)[1]
        out.write(f"[{tid}] {times(pid, tid)} {read(task + '/syscall').strip()}\n    {' < '.join(stack(pid, tid))}\n")
    for path in glob.glob("/sys/kernel/debug/kvm/*/vcpu*/*") + glob.glob("/sys/kernel/debug/kvm/*/*"):
        if os.path.isfile(path) and os.path.getsize(path) == 0 and not path.endswith(("mmu_rmaps_stat", "stats")):
            out.write(f"{path.split('kvm/', 1)[1]}={read(path).strip()[:60]} ")
    try:
        taken = subprocess.run(
            ["eu-stack", "-m", "-p", str(pid)], capture_output=True, text=True, timeout=30
        )
        out.write("\n" + taken.stdout + taken.stderr)
    except subprocess.TimeoutExpired:
        out.write("\neu-stack took too long\n")
    out.write(f"--- took {time.time() - now:.2f} s\n")


class Monitor(threading.Thread):
    """Asks QEMU every few seconds what each virtual CPU runs, whenever the harness leaves
    its monitor free."""

    def run(self):
        while True:
            try:
                self.follow()
            except (OSError, ValueError) as error:
                out.write(f"monitor: {error!r}\n")
            time.sleep(4)

    def follow(self):
        with socket.socket(socket.AF_UNIX) as link:
            link.settimeout(5)
            link.connect(SOCKET)
            lines = link.makefile("rw")
            lines.readline()

            def ask(command, **arguments):
                lines.write(json.dumps({"execute": command, "arguments": arguments}) + "\n")
                lines.flush()
                while True:
                    answer = json.loads(lines.readline())
                    if "return" in answer or "error" in answer:
                        return answer.get("return", answer)

            ask("qmp_capabilities")
            for _ in range(3):
                text = str(ask("human-monitor-command", **{"command-line": "info registers -a"}))
                found = re.findall(r"RIP=(\w+) RFL=(\w+)|RSP=(\w+)|CPL=(\d)|HLT=(\d)", text)
                out.write(f"rip {time.time():.3f} " + " ".join("".join(f) for f in found) + "\n")
                time.sleep(0.05)


SOCKET = sys.argv[2]
Monitor(daemon=True).start()
subprocess.run(["mount", "-t", "debugfs", "none", "/sys/kernel/debug"], check=False)
pid, before, stuck, busy, dumps, last_dump, last_line = None, {}, {}, 0, 0, 0, 0
while True:
    time.sleep(0.2)
    now = time.time()
    if pid is None or not os.path.exists(f"/proc/{pid}/stat"):
        pid, before, stuck, busy, dumps, cpus = qemu(), {}, {}, 0, 0, set()
        if pid:
            out.write(f"=== {now:.3f} QEMU {pid}\n")
        continue
    if len(cpus) < 2:
        for task in glob.glob(f"/proc/{pid}/task/*"):
            running = KVM_RUN in read(f"{task}/syscall")
            if running and "vhost" not in read(f"{task}/stack"):
                cpus.add(int(task.rsplit("/", 1)[1]))
    reasons, line = [], []
    for tid in [pid, *sorted(cpus)]:
        current = times(pid, tid)
        if current is None:
            continue
        old = before.get(tid)
        before[tid] = current
        frames = stack(pid, tid)
        line.append(f"{tid}:{current} {'<'.join(frames[:4])}")
        if old is None:
            continue
        waiting = any(word in frame for frame in frames for word in WAITING)
        still = old[2:] == current[2:] and not waiting
        stuck[tid] = stuck.get(tid, 0) + 1 if still else 0
        if stuck[tid] % 10 == 5:
            reasons.append(f"{tid} stuck")
        if tid == pid:
            busy = busy + 1 if sum(current[2:4]) - sum(old[2:4]) >= 0.15 * TICK else 0
            if busy % 10 == 5:
                reasons.append("main busy")
    if now - last_line >= 1:
        last_line = now
        out.write(f"{now:.3f} {' | '.join(line)} load {read('/proc/loadavg').split()[0]}\n")
        out.write("    io " + read("/proc/pressure/io").replace("\n", " ") + "cpu " + read("/proc/pressure/cpu").replace("\n", " ") + "\n")
    if reasons and dumps < 30 and now - last_dump > 1:
        dumps += 1
        last_dump = now
        dump(pid, reasons)
