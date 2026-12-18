#!/usr/bin/env python3
"""Build the first XILI userland desktop and verify its UEFI framebuffer."""
import shutil
import subprocess
import sys
import time
import os
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / "tools"
SERIAL = Path("/tmp/xili-desktop-serial.log")
SCREEN = Path("/tmp/xili-desktop-screen.ppm")
PNG = Path("/tmp/xili-desktop-screen.png")
VARS = Path("/tmp/xili-desktop-vars.fd")
CODE = Path("/usr/share/OVMF/OVMF_CODE_4M.fd")
VARS_TEMPLATE = Path("/usr/share/OVMF/OVMF_VARS_4M.fd")
INITRD = Path("/tmp/xili-desktop-initrd.cpio")
ELF = TOOLS / "desktop.elf"


def run(command, **kwargs):
    subprocess.run(command, cwd=ROOT, check=True, **kwargs)


def main():
    for path in (SERIAL, SCREEN, PNG):
        path.unlink(missing_ok=True)

    run(["nasm", "-f", "elf64", "-o", str(TOOLS / "desktop.o"),
         str(TOOLS / "desktop.s")])
    run(["ld", "-o", str(ELF), str(TOOLS / "desktop.o")])
    run([sys.executable, str(TOOLS / "mk-initrd.py"), str(INITRD),
         str(ELF)])

    env = dict(os.environ)
    env["XILI_INITRD"] = str(INITRD)
    env["XILI_USERLAND"] = "desktop.elf"
    for target in ("build", "iso-uefi"):
        run(["make", target], env=env, stdout=subprocess.DEVNULL)

    shutil.copyfile(VARS_TEMPLATE, VARS)
    qemu = subprocess.Popen([
        "qemu-system-x86_64", "-machine", "q35",
        "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={CODE}",
        "-drive", f"if=pflash,format=raw,unit=1,file={VARS}",
        "-cdrom", str(ROOT / "xili-uefi.iso"), "-m", "512M",
        "-display", "none", "-serial", f"file:{SERIAL}",
        "-monitor", "stdio", "-no-reboot",
    ], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL,
       stderr=subprocess.STDOUT)
    try:
        deadline = time.time() + 90
        data = b""
        while time.time() < deadline:
            if SERIAL.exists():
                data = SERIAL.read_bytes()
                if b"XILI_DESKTOP_READY" in data or b"XILI_DESKTOP_FAILED" in data:
                    break
            if qemu.poll() is not None:
                break
            time.sleep(0.1)
        if b"XILI_DESKTOP_READY" not in data:
            print("ECHEC: le userland n'a pas terminé le dessin du bureau")
            print(data.decode(errors="replace")[-5000:])
            return 1
        if qemu.stdin is None:
            raise RuntimeError("entrée du moniteur QEMU indisponible")
        qemu.stdin.write(f"screendump {SCREEN}\n".encode())
        qemu.stdin.flush()
        deadline = time.time() + 10
        while not SCREEN.exists() and time.time() < deadline:
            time.sleep(0.1)
        if not SCREEN.exists():
            print("ECHEC: aucune capture framebuffer QEMU")
            return 1
        creates = data.count(b"wm: /dev/wm write op=0x01")
        fills = data.count(b"wm: /dev/wm write op=0x02")
        if creates != 6 or fills != 12:
            print(f"ECHEC: commandes graphiques reçues: {creates} créations, {fills} dessins")
            print(data.decode(errors="replace")[-5000:])
            return 1
    finally:
        qemu.terminate()
        try:
            qemu.wait(timeout=5)
        except subprocess.TimeoutExpired:
            qemu.kill()
            qemu.wait()

    image = Image.open(SCREEN).convert("RGB")
    image.save(PNG)
    expected = {
        (55, 119): (255, 107, 45),    # icône Fichiers
        (111, 119): (255, 197, 61),   # icône Applications
        (167, 119): (130, 175, 200),  # icône Paramètres
        (223, 119): (245, 241, 230),  # icône Terminal
        (279, 119): (75, 88, 112),    # icône Corbeille
        (335, 119): (63, 155, 116),   # icône Réseau
    }
    if image.size != (1024, 768):
        print(f"ECHEC: résolution inattendue {image.width}x{image.height}")
        return 1
    for point, color in expected.items():
        actual = image.getpixel(point)
        if actual != color:
            print(f"ECHEC: pixel {point}: attendu {color}, obtenu {actual}")
            print(f"Capture: {PNG}")
            return 1
    print("TEST OK — fond logo et six icônes dessinés par le userland")
    print(f"Capture: {PNG}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
