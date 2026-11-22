#!/usr/bin/env python3
# test-wm.py -- J7.4+ window manager test
import os
import fcntl
import select
import shutil
import subprocess
import sys
import time

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ISO = sys.argv[1] if len(sys.argv) > 1 else os.path.join(REPO, "xili.iso")
SERIAL = "/tmp/xili-wm-serial.log"

PROBE_DIR = os.path.join(REPO, "tools")
PROBE_NAME = "wm_demo"
PROBE_SRC = os.path.join(PROBE_DIR, PROBE_NAME + ".elf")

EXPECTED = [
    b"XILI - noyau x86-64 (Rust)",
    b"J7.4: PS/2 init done",
    b"wm: fenetre",
    b"wm: /dev/wm write op=0x01",
    b"wm: /dev/wm write op=0x02",
    b"wm: /dev/wm write op=0x04",
    b"wm: /dev/wm write op=0x05",
]

FAIL = 0


def log(msg):
    print(msg, flush=True)


def panic(msg):
    log(msg)
    sys.exit(1)


def qemu_nonblocking_read(fileno, timeout=0.5):
    r, _, _ = select.select([fileno], [], [], timeout)
    if r:
        fl = fcntl.fcntl(fileno, fcntl.F_GETFL)
        fcntl.fcntl(fileno, fcntl.F_SETFL, fl | os.O_NONBLOCK)
        try:
            return os.read(fileno, 65536)
        finally:
            fcntl.fcntl(fileno, fcntl.F_SETFL, fl)
    return b""


def wait_for_marker(qemu, marker, timeout, log_prefix):
    buf = b""
    start = time.time()
    while time.time() - start < timeout:
        if qemu.poll() is not None:
            return False, buf
        chunk = qemu_nonblocking_read(qemu.stdout.fileno())
        if chunk:
            buf += chunk
            if marker in buf:
                return True, buf
        else:
            time.sleep(0.05)
    return False, buf


def build_initrd_and_iso():
    initrd = "/tmp/xili-wm-initrd.cpio"
    if os.path.exists(initrd):
        os.unlink(initrd)
    if os.path.exists(PROBE_SRC):
        shutil.copy(PROBE_SRC, os.path.join(PROBE_DIR, PROBE_NAME))
    cmd = [
        sys.executable,
        os.path.join(PROBE_DIR, "mk-initrd.py"),
        initrd, PROBE_NAME,
    ]
    subprocess.run(cmd, check=True, capture_output=True)
    return initrd


def main():
    global FAIL
    log("=== test-wm.py -- J7.4+ window manager ===")

    log("1. Construction de l'initrd avec wm_demo.elf ...")
    try:
        initrd = build_initrd_and_iso()
        log("   initrd OK: " + initrd)
    except Exception as e:
        panic("Echec de la construction de l'initrd: " + str(e))

    log("2. Lancement de QEMU ...")
    qemu_cmd = [
        "qemu-system-x86_64",
        "-machine", "pc",
        "-m", "256",
        "-net", "none",
        "-drive", "file=" + ISO + ",format=raw,if=ide",
        "-drive", "file=" + initrd + ",format=raw,if=floppy",
        "-serial", "file:" + SERIAL,
        "-nographic",
        "-monitor", "none",
        "-no-reboot",
    ]
    try:
        qemu = subprocess.Popen(
            qemu_cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            preexec_fn=os.setsid,
        )
    except FileNotFoundError:
        panic("QEMU introuvable. Installez qemu-system-x86_64.")

    log("3. Lecture de la sortie serie ...")
    all_ok = True
    for marker in EXPECTED:
        ok, buf = wait_for_marker(qemu, marker, 30, marker)
        if ok:
            log("   [OK] '" + marker.decode(errors="replace") + "' trouve")
        else:
            log("   [FAIL] '" + marker.decode(errors="replace") + "' absent")
            log("     (buffer: " + str(buf[-2000:]) + ")")
            all_ok = False

    if qemu.poll() is not None:
        log("   QEMU termine avec code " + str(qemu.returncode))
        all_ok = False
    else:
        log("   QEMU still running (expected)")

    log("=== RESULTAT ===")
    if all_ok:
        log("TEST Wm: P A S S E")
        sys.exit(0)
    else:
        log("TEST Wm: E C H E C")
        sys.exit(1)


if __name__ == "__main__":
    main()
