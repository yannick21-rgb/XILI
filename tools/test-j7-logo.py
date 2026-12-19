#!/usr/bin/env python3
"""Boot OVMF and confirm the XILI splash is rendered in the framebuffer."""
import shutil
import subprocess
import sys
import time
from pathlib import Path

from PIL import Image, ImageChops

ROOT = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else Path(__file__).resolve().parents[1]
SERIAL = Path("/tmp/xili-logo-serial.log")
SCREEN = Path("/tmp/xili-logo-screen.ppm")
VARS = Path("/tmp/xili-logo-vars.fd")
CODE = "/usr/share/OVMF/OVMF_CODE_4M.fd"
VARS_TEMPLATE = "/usr/share/OVMF/OVMF_VARS_4M.fd"


def wait_for_marker(timeout=90):
    deadline = time.time() + timeout
    while time.time() < deadline:
        if SERIAL.exists() and b"J7.1: logo XILI affiche" in SERIAL.read_bytes():
            return True
        time.sleep(0.25)
    return False


def main():
    for path in (SERIAL, SCREEN):
        path.unlink(missing_ok=True)
    shutil.copyfile(VARS_TEMPLATE, VARS)
    qemu = subprocess.Popen([
        "qemu-system-x86_64", "-machine", "q35",
        "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={CODE}",
        "-drive", f"if=pflash,format=raw,unit=1,file={VARS}",
        "-cdrom", str(ROOT / "xili-uefi.iso"), "-m", "512M",
        "-display", "none", "-serial", f"file:{SERIAL}",
        "-monitor", "stdio", "-no-reboot",
    ], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT)
    try:
        if not wait_for_marker():
            print("ECHEC: le noyau n'a pas affiché le marqueur du logo")
            if SERIAL.exists():
                print(SERIAL.read_text(errors="replace")[-2500:])
            return 1
        time.sleep(1)
        assert qemu.stdin is not None
        qemu.stdin.write(f"screendump {SCREEN}\n".encode())
        qemu.stdin.flush()
        deadline = time.time() + 10
        while not SCREEN.exists() and time.time() < deadline:
            time.sleep(0.1)
        if not SCREEN.exists():
            print("ECHEC: QEMU n'a pas produit la capture framebuffer")
            return 1
    finally:
        qemu.terminate()
        try:
            qemu.wait(timeout=5)
        except subprocess.TimeoutExpired:
            qemu.kill()
            qemu.wait()

    actual = Image.open(SCREEN).convert("RGB")
    splash = Image.frombytes(
        "RGB", (720, 265), (ROOT / "assets/logo/xili-splash.rgb").read_bytes()
    )
    expected = Image.new("RGB", actual.size, (18, 20, 32))
    left = (actual.width - splash.width) // 2
    top = (actual.height - splash.height) // 2
    expected.paste(splash, (left, top))

    # Le bureau dessine barre/panneau/dock et les fenêtres par-dessus le
    # splash : on vérifie le logo sur le cœur de l'image, hors overlays.
    inset = 60
    box = (left + inset, top + inset,
           left + splash.width - inset, top + splash.height - inset)
    region = actual.crop(box)
    expected_region = splash.crop((
        inset, inset, splash.width - inset, splash.height - inset,
    ))
    diff = ImageChops.difference(region, expected_region)
    changed = Image.eval(diff.convert("L"), lambda px: 255 if px > 12 else 0)
    changed_count = sum(1 for px in changed.getdata() if px)
    checked_count = region.width * region.height
    match = 1.0 - changed_count / checked_count
    print(f"capture framebuffer : {actual.width}x{actual.height}")
    print(f"logo XILI concordance (cœur) : {match:.1%}")
    if match < 0.98:
        print("ECHEC: le logo attendu n'est pas rendu comme prévu")
        return 1
    print("TEST OK — logo XILI visible au démarrage UEFI")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
