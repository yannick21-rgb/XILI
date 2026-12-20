#!/usr/bin/env python3
"""Build the XILI desktop ISO and verify UEFI/GOP and BIOS/VBE output."""
import shutil
import subprocess
import time
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
SERIAL = Path("/tmp/xili-desktop-serial.log")
SCREEN = Path("/tmp/xili-desktop-screen.ppm")
PNG = Path("/tmp/xili-desktop-screen.png")
BIOS_SERIAL = Path("/tmp/xili-desktop-bios-serial.log")
BIOS_SCREEN = Path("/tmp/xili-desktop-bios-screen.ppm")
VARS = Path("/tmp/xili-desktop-vars.fd")
CODE = Path("/usr/share/OVMF/OVMF_CODE_4M.fd")
VARS_TEMPLATE = Path("/usr/share/OVMF/OVMF_VARS_4M.fd")


def main():
    for path in (SERIAL, SCREEN, PNG):
        path.unlink(missing_ok=True)
    for path in (BIOS_SERIAL, BIOS_SCREEN):
        path.unlink(missing_ok=True)

    subprocess.run(["make", "iso-desktop"], cwd=ROOT, check=True)

    shutil.copyfile(VARS_TEMPLATE, VARS)
    qemu = subprocess.Popen([
        "qemu-system-x86_64", "-machine", "q35",
        "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={CODE}",
        "-drive", f"if=pflash,format=raw,unit=1,file={VARS}",
        "-cdrom", str(ROOT / "xili-desktop-uefi.iso"), "-m", "512M",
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
        (55, 112): (255, 107, 45),    # icône Fichiers
        (111, 112): (255, 197, 61),   # icône Applications
        (167, 112): (130, 175, 200),  # icône Paramètres
        (223, 112): (245, 241, 230),  # icône Terminal
        (279, 112): (75, 88, 112),    # icône Corbeille
        (335, 112): (63, 155, 116),   # icône Réseau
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

    # Même image en BIOS/SeaBIOS : le tag framebuffer Multiboot2 demande VBE.
    qemu_bios = subprocess.Popen([
        "qemu-system-x86_64", "-machine", "pc",
        "-cdrom", str(ROOT / "xili-desktop-uefi.iso"), "-m", "512M",
        "-display", "none", "-serial", f"file:{BIOS_SERIAL}",
        "-monitor", "stdio", "-no-reboot",
    ], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL,
       stderr=subprocess.STDOUT)
    try:
        deadline = time.time() + 60
        bios_data = b""
        while time.time() < deadline:
            if BIOS_SERIAL.exists():
                bios_data = BIOS_SERIAL.read_bytes()
                if b"XILI_DESKTOP_READY" in bios_data:
                    break
            if qemu_bios.poll() is not None:
                break
            time.sleep(0.1)
        if b"XILI_DESKTOP_READY" not in bios_data:
            print("ECHEC: le chemin BIOS n'a pas rendu le bureau")
            print(bios_data.decode(errors="replace")[-4000:])
            return 1
        if b"framebuffer 1024x768 bpp=32" not in bios_data:
            print("ECHEC: GRUB BIOS n'a pas transmis le framebuffer VBE attendu")
            return 1
        if qemu_bios.stdin is None:
            raise RuntimeError("entrée du moniteur QEMU BIOS indisponible")
        qemu_bios.stdin.write(f"screendump {BIOS_SCREEN}\n".encode())
        qemu_bios.stdin.flush()
        deadline = time.time() + 10
        while not BIOS_SCREEN.exists() and time.time() < deadline:
            time.sleep(0.1)
        if not BIOS_SCREEN.exists():
            print("ECHEC: QEMU BIOS n'a pas produit de capture")
            return 1
    finally:
        qemu_bios.terminate()
        try:
            qemu_bios.wait(timeout=5)
        except subprocess.TimeoutExpired:
            qemu_bios.kill()
            qemu_bios.wait()

    bios_image = Image.open(BIOS_SCREEN).convert("RGB")
    if bios_image.size != (1024, 768):
        print(f"ECHEC: framebuffer BIOS inattendu {bios_image.width}x{bios_image.height}")
        return 1
    for point, color in expected.items():
        actual = bios_image.getpixel(point)
        if actual != color:
            print(f"ECHEC BIOS: pixel {point}: attendu {color}, obtenu {actual}")
            return 1

    print("TEST OK — logo + bureau vérifiés en UEFI/GOP et BIOS/VBE")
    print(f"Capture: {PNG}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
