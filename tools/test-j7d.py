#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
test-j7d.py — Preuve J7.3 : lecture des événements via /dev/input/event11
(clavier) et /dev/input/event12 (souris).

Le noyau (feature XILI_USERLAND) lance "probe_j7d" en tant que programme
d'initrd. Le probe ouvre les deux nœuds CharDev /dev/input/event11/12,
fait des lectures non-bloquantes, puis imprime sur le fichier série (fd 1 =
/dev/tty => écran série).

Usage : python3 tools/test-j7d.py [path_to_xili_iso]
"""
import os
import fcntl
import shutil
import subprocess
import sys
import time

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ISO = sys.argv[1] if len(sys.argv) > 1 else os.path.join(REPO, "xili.iso")
SERIAL = "/tmp/xili-j7d-serial.log"
PROBE_SRC = os.path.join(REPO, "tools", "probe_j7d.elf")
PROBE_NAME = "probe_j7d"            # exactement ce que run_initrd_elf("probe_j7d") cherche

EXPECTED = [
    b"probe_j7d: OK",        # probe a ouvert les deux evdev et tourne
    b"keyboard: ",           # donnees clavier lues via event11
    b"mouse:     ",          # donnees souris lues via event12
]

FAIL = 0


def log(msg):
    print(msg, flush=True)

def panic(msg):
    log(msg)
    sys.exit(1)

def qemu_nonblocking_read(fileno, timeout=0.5):
    """Lire ce qui est disponible sur le pipe, sans bloquer."""
    import select, fcntl, os
    fl = fcntl.fcntl(fileno, fcntl.F_GETFL)
    fcntl.fcntl(fileno, fcntl.F_SETFL, fl | os.O_NONBLOCK)
    try:
        r, _, _ = select.select([fileno], [], [], timeout)
        if r:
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

def build_initrd_and_iso(env):
    initrd = "/tmp/xili-j7d-initrd.cpio"
    if os.path.exists(initrd):
        os.unlink(initrd)
    # Le noyau cherche "probe_j7d" (sans .elf) dans l'initrd; on copie
    # probe_j7d.elf vers un fichier portant exactement ce nom.
    if os.path.exists(PROBE_SRC):
        shutil.copy(PROBE_SRC, os.path.join(REPO, "tools", PROBE_NAME))
    cmd = [
        sys.executable, os.path.join(REPO, "tools", "mk-initrd.py"), initrd,
        os.path.join(REPO, "target", "x86_64-unknown-linux-gnu", "release", "kernel"),
        os.path.join(REPO, "tools", PROBE_NAME),
        os.path.join(REPO, "tools", "hello.elf"),
        os.path.join(REPO, "tools", "shell.elf"),
    ]
    res = subprocess.run(cmd, capture_output=True, text=True)
    if res.returncode != 0:
        panic(f"ERREUR initrd: {res.stderr}")
    env["XILI_INITRD"] = initrd
    env["XILI_USERLAND"] = "probe_j7d"
    res = subprocess.run(["make", "build"], cwd=REPO, capture_output=True, text=True, env=env)
    if res.returncode != 0:
        panic(f"ERREUR build: {res.stderr}\n{res.stdout}")
    res = subprocess.run(["make", "iso"], cwd=REPO, capture_output=True, text=True, env=env)
    if res.returncode != 0:
        panic(f"ERREUR iso: {res.stderr}")

def main():
    global FAIL
    log("=== test-j7d (J7.3) ===")
    env = dict(os.environ)
    build_initrd_and_iso(env)

    # Lancer QEMU
    os.unlink(SERIAL) if os.path.exists(SERIAL) else None
    cmd = [
        "qemu-system-x86_64", "-cdrom", ISO, "-m", "512M",
        "-nographic", "-monitor", "none", "-no-reboot", "-display", "none",
    ]
    qemu = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)

    try:
        # Attendre J7.3 (clavier + souris PS/2 détectés)
        ok, buf = wait_for_marker(qemu, b"J7.3: PS/2 souris detectee", 90, "boot")
        if not ok:
            panic(f"ERREUR: pas J7.3. Log: {buf.decode(errors='replace')[-2000:]}")

        log("J7.3 detecte. Probe lance en tant que programme d'initrd...")

        ok, buf = wait_for_marker(qemu, b"probe_j7d: OK", 60, "probe")
        if not ok:
            # Le probe peut afficher les donnees sans "OK" si une lecture echoua.
            # On affiche tout pour diagnostiquer.
            log("pas 'probe_j7d: OK' immediatement; lecture suite...")
            time.sleep(5)
            ok2, buf2 = wait_for_marker(qemu, b"probe_j7d: OK", 30, "probe2")
            if not ok2:
                log("=== SÉRIE (dernier 3000 octets) ===")
                log(buf[-3000:].decode(errors="replace"))
                panic(f"ERREUR: probe ne s'exécute pas. Log partiel: {buf.decode(errors='replace')[:500]}")

        # Lire la suite de la série
        _fd = qemu.stdout.fileno()
        _fl = fcntl.fcntl(_fd, fcntl.F_GETFL)
        fcntl.fcntl(_fd, fcntl.F_SETFL, _fl | os.O_NONBLOCK)
        try:
            LOG_BUDGET = 45.0
            deadline = time.time() + LOG_BUDGET
            log_data = buf
            while time.time() < deadline:
                if qemu.poll() is not None:
                    break
                chunk = qemu_nonblocking_read(_fd)
                if chunk:
                    log_data += chunk
        finally:
            fcntl.fcntl(_fd, fcntl.F_SETFL, _fl)

        if qemu.poll() is None:
            qemu.terminate()
            try: qemu.wait(timeout=3)
            except subprocess.TimeoutExpired: qemu.kill()

        log("=== SÉRIE XILI ===")
        useful = [l for l in log_data.splitlines() if l.strip() and set(l.strip()) != {"T"}]
        for line in useful[-30:]:
            print(line[:200].decode(errors="replace"))

        log("=== VÉRIFICATION ===")
        all_ok = True
        for marker in EXPECTED:
            if marker in log_data:
                log(f"  OK  {marker.decode(errors='replace')}")
            else:
                log(f"  MANQUANT  {marker.decode(errors='replace')}")
                all_ok = False

        if all_ok:
            log("\nTEST J7.3 OK : lecture evdev OK")
            return 0
        else:
            log(f"\nTEST J7.3 ECHEC : marqueurs manquants")
            return 1
    finally:
        qemu.terminate()
        try: qemu.wait(timeout=5)
        except subprocess.TimeoutExpired: qemu.kill()

if __name__ == "__main__":
    sys.exit(main())
