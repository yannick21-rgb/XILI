#!/usr/bin/env python3
"""Gate P1 — barre haute du bureau (DESIGN.md §10.1).

Boote xili.iso sous OVMF (le même chemin qu'un portable réel), capture le
framebuffer et vérifie la structure de la barre :

  - bande de 36 px en `surface` + filet inférieur `rule` ;
  - emblème 24 px à gauche (pixel exact de l'asset) ;
  - horloge RTC à droite (le ':' déterministe de « DD/MM HH:MM ») ;
  - bascule de thème présente (libellé en `text-dim`) ;
  - PLUS de panneau latéral ni de dock (fond splash intact).

Le journal série doit annoncer la barre haute.
"""
import shutil
import subprocess
import time
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
SERIAL = Path("/tmp/xili-barre-serial.log")
SCREEN = Path("/tmp/xili-barre-screen.ppm")
PNG = Path("/tmp/xili-barre-screen.png")
VARS = Path("/tmp/xili-barre-vars.fd")
CODE = "/usr/share/OVMF/OVMF_CODE_4M.fd"
VARS_TEMPLATE = "/usr/share/OVMF/OVMF_VARS_4M.fd"

# Jetons (DESIGN.md §4.3, thème sombre par défaut)
SURFACE = (0x20, 0x22, 0x2B)
RULE = (0x2B, 0x2D, 0x35)
TEXT_DIM = (0x8F, 0x8E, 0x8D)
SPLASH_BG = (0x12, 0x14, 0x20)   # fond du splash (fb.rs SPLASH_BG)

BAR_H = 36
BAR_TEXT_Y = (BAR_H - 7) // 2       # texte 5x7 centre dans la barre (14)
CLOCK_X = 1024 - 8 - 11 * 6      # horloge « DD/MM HH:MM » (11 chars x 6 px)


def fail(msg, data=b""):
    print(f"ECHEC: {msg}")
    if data:
        print(data.decode(errors="replace")[-4000:])
    print(f"Capture: {PNG}")
    return 1


def main():
    for path in (SERIAL, SCREEN, PNG):
        path.unlink(missing_ok=True)

    subprocess.run(["make", "iso"], cwd=ROOT, check=True)

    shutil.copyfile(VARS_TEMPLATE, VARS)
    qemu = subprocess.Popen([
        "qemu-system-x86_64", "-machine", "q35",
        "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={CODE}",
        "-drive", f"if=pflash,format=raw,unit=1,file={VARS}",
        "-cdrom", str(ROOT / "xili.iso"), "-m", "512M",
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
                if b"barre haute dessin" in data or b"XILI_DESKTOP_FAILED" in data:
                    break
            if qemu.poll() is not None:
                break
            time.sleep(0.1)
        if b"barre haute dessin" not in data:
            return fail("le noyau n'a pas dessine la barre haute", data)
        if qemu.stdin is None:
            raise RuntimeError("entree du moniteur QEMU indisponible")
        qemu.stdin.write(f"screendump {SCREEN}\n".encode())
        qemu.stdin.flush()
        deadline = time.time() + 10
        while not SCREEN.exists() and time.time() < deadline:
            time.sleep(0.1)
        if not SCREEN.exists():
            return fail("aucune capture framebuffer QEMU")
    finally:
        qemu.terminate()
        try:
            qemu.wait(timeout=5)
        except subprocess.TimeoutExpired:
            qemu.kill()
            qemu.wait()

    image = Image.open(SCREEN).convert("RGB")
    image.save(PNG)
    if image.size != (1024, 768):
        return fail(f"resolution inattendue {image.width}x{image.height}")

    # 1. Bande de la barre : surface (au-dessus du texte, hors emblème).
    px = image.getpixel((200, 4))
    if px != SURFACE:
        return fail(f"pixel (200,4): surface attendu {SURFACE}, obtenu {px}")

    # 2. Filet inferieur de la barre (y = BAR_H - 1).
    px = image.getpixel((200, BAR_H - 1))
    if px != RULE:
        return fail(f"pixel (200,35): filet {RULE} attendu, obtenu {px}")

    # 3. Emblème 24 px a (8,6) : pixel central exact de l'asset.
    emblem = Image.frombytes(
        "RGB", (24, 24), (ROOT / "assets/logo/xili-embleme.rgb").read_bytes()
    )
    expected = emblem.getpixel((12, 12))
    px = image.getpixel((8 + 12, 6 + 12))
    if px != expected:
        return fail(f"emblem (20,18): attendu {expected}, obtenu {px}")

    # 4. Horloge RTC : le ':' du format « DD/MM HH:MM » tombe toujours
    #    au caractere 8, colonne 2, ligne 2 -> (CLOCK_X + 50, 16).
    px = image.getpixel((CLOCK_X + 8 * 6 + 2, BAR_TEXT_Y + 2))
    if px != TEXT_DIM:
        return fail(f"horloge (1000,16): attendu {TEXT_DIM}, obtenu {px}")

    # 5. Bascule de thème : libellé « CLAIR » en text-dim, a gauche de
    #    l'horloge (au moins 5 pixels d'encre sur la boite).
    box = image.crop((CLOCK_X - 60, 12, CLOCK_X - 4, 24))
    ink = sum(1 for p in box.getdata() if p == TEXT_DIM)
    if ink < 5:
        return fail(f"bascule de thème: seulement {ink} pixels d'encre")

    # 6. Ni panneau lateral (ancien 0x182838) ni dock (ancien 0x204060) :
    #    le fond reste le splash XILI.
    for point in ((10, 300), (512, 750)):
        px = image.getpixel(point)
        if px != SPLASH_BG:
            return fail(f"pixel {point}: fond splash {SPLASH_BG} attendu, "
                        f"obtenu {px} (panneau ou dock résiduel ?)")

    print("TEST OK — barre haute §10.1 (surface + filet + emblème + "
          "horloge + thème, ni panneau ni dock)")
    print(f"Capture: {PNG}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
