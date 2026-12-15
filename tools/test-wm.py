#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""test-wm.py — porte d'acceptation J7.4 : protocole /dev/wm bout en bout.

Le noyau est recompilé avec XILI_USERLAND=wm_demo : le programme userland
assemblé (tools/wm_demo.s) ouvre /dev/wm, crée une fenêtre, lit son id,
remplit la surface, interroge POLL puis quitte. La preuve est double :
chains de flux émises par le noyau (commandes reçues) ET marqueur écrit
par le userland après avoir parcouru tout le protocole.

Usage : python3 tools/test-wm.py
"""
import fcntl
import os
import select
import shutil
import subprocess
import sys
import time

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TOOLS = os.path.join(REPO, "tools")
ISO = os.path.join(REPO, "xili-uefi.iso")
OVMF_CODE = "/usr/share/OVMF/OVMF_CODE_4M.fd"
OVMF_VARS = "/usr/share/OVMF/OVMF_VARS_4M.fd"
SERIAL = "/tmp/xili-wm-serial.log"
KERNEL = os.path.join(REPO, "target", "x86_64-unknown-linux-gnu", "release", "kernel")
PROBE_SRC = os.path.join(TOOLS, "wm_demo.elf")
PROBE_NAME = "wm_demo"  # nom exact demandé par run_initrd_elf()
INITRD = "/tmp/xili-wm-initrd.cpio"

# Marqueurs ASCII uniquement (la série peut tronquer les octets UTF-8).
EXPECTED = [
    b"wm: /dev/wm write op=0x01",
    b"wm: /dev/wm write op=0x02",
    b"wm: /dev/wm write op=0x04",
    b"wm: /dev/wm write op=0x05",
    b"wm_demo: OK",
    b"WM_DEMO_PROT",
]


def mk_pos(log_data: bytes) -> int:
    """Position du marqueur final (0 si absent)."""
    return log_data.find(b"WM_DEMO_PROT")


def log(msg):
    print(msg, flush=True)


def panic(msg):
    log(msg)
    sys.exit(1)


def read_nonblocking(fileno, timeout=0.3):
    r, _, _ = select.select([fileno], [], [], timeout)
    if not r:
        return b""
    fl = fcntl.fcntl(fileno, fcntl.F_GETFL)
    fcntl.fcntl(fileno, fcntl.F_SETFL, fl | os.O_NONBLOCK)
    try:
        return os.read(fileno, 65536)
    except BlockingIOError:
        return b""
    finally:
        fcntl.fcntl(fileno, fcntl.F_SETFL, fl)


def build():
    """Assemble le probe, construit l'initrd, recompile noyau + ISO."""
    subprocess.run(["nasm", "-f", "elf64", "-o",
                    os.path.join(TOOLS, "wm_demo.o"),
                    os.path.join(TOOLS, "wm_demo.s")], check=True)
    subprocess.run(["ld", "-o", PROBE_SRC,
                    os.path.join(TOOLS, "wm_demo.o")], check=True)
    shutil.copy(PROBE_SRC, os.path.join(TOOLS, PROBE_NAME))

    if os.path.exists(INITRD):
        os.unlink(INITRD)
    subprocess.run([
        sys.executable, os.path.join(TOOLS, "mk-initrd.py"), INITRD,
        KERNEL,
        os.path.join(TOOLS, PROBE_NAME),
        os.path.join(TOOLS, "hello.elf"),
        os.path.join(TOOLS, "shell.elf"),
    ], check=True)

    env = dict(os.environ)
    env["XILI_INITRD"] = INITRD
    env["XILI_USERLAND"] = PROBE_NAME
    for target in ("build", "iso-uefi"):
        res = subprocess.run(["make", target], cwd=REPO, env=env,
                             capture_output=True, text=True)
        if res.returncode != 0:
            panic("ERREUR make %s: %s\n%s" % (target, res.stderr, res.stdout))
    shutil.copy(OVMF_VARS, os.path.join(REPO, "ovmf-vars.fd"))


def main():
    log("=== test-wm (J7.4) ===")
    try:
        build()
    except (subprocess.CalledProcessError, OSError) as e:
        panic("ERREUR de compilation: %s" % e)
    log("noyau + ISO construits avec XILI_USERLAND=wm_demo")

    if os.path.exists(SERIAL):
        os.unlink(SERIAL)
    qemu = subprocess.Popen([
        "qemu-system-x86_64", "-machine", "q35",
        "-drive", "if=pflash,format=raw,unit=0,readonly=on,file=" + OVMF_CODE,
        "-drive", "if=pflash,format=raw,unit=1,file=" +
        os.path.join(REPO, "ovmf-vars.fd"),
        "-cdrom", ISO, "-m", "512M", "-display", "none",
        "-serial", "file:" + SERIAL, "-monitor", "none", "-no-reboot",
    ], stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT)

    log_data = b""
    try:
        deadline = time.time() + 90
        while time.time() < deadline:
            try:
                with open(SERIAL, "rb") as f:
                    log_data = f.read()
            except OSError:
                pass
            if b"WM_DEMO_PROTOCOL_OK" in log_data:
                break
            if qemu.poll() is not None:
                break
            time.sleep(0.1)
    finally:
        if qemu.poll() is None:
            qemu.terminate()
            try:
                qemu.wait(timeout=5)
            except subprocess.TimeoutExpired:
                qemu.kill()

    log("=== VERIFICATION ===")
    all_ok = True
    for marker in EXPECTED:
        if marker in log_data:
            log("  OK  " + marker.decode(errors="replace"))
        else:
            log("  MANQUANT  " + marker.decode(errors="replace"))
            all_ok = False

    if not all_ok:
        useful = [l for l in log_data.splitlines()
                  if l.strip() and set(l.strip()) != {ord("T")}]
        log("=== SERIE (fin) ===")
        for line in useful[-25:]:
            log(line[:200].decode(errors="replace"))

    # Les 4 commandes doivent être reçues, le marqueur final écrit
    # (userland vivant), puis le noyau logguer la fin du programme.
    # Le journal série mélange console/userland : on prend la dernière
    # occurrence du marqueur et la trace d'exit qui suit.
    found = [log_data.find(m) for m in EXPECTED[:4]]
    present = all(p >= 0 for p in found)
    marker = log_data.rfind(b"WM_DEMO_PROT")
    quit_pos = log_data.rfind(b"op=0x05")
    exited = log_data.find(b"processus ELF termine", marker) > marker > 0
    done = present and exited and quit_pos > 0

    if done:
        log("\nTEST OK — J7.4 /dev/wm (fenetre + DRAW_FILL + POLL + QUIT)")
        return 0
    log("\nTEST ECHEC — J7.4 /dev/wm")
    if not present:
        log("  (une commande n'a jamais été reçue)")
    return 1


if __name__ == "__main__":
    sys.exit(main())
