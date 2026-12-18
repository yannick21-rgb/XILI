#!/usr/bin/env python3
"""Extract the dark full XILI logo variant from the approved color PDF."""
from pathlib import Path
import subprocess
import tempfile
from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
source = ROOT / "xili-design/Logo en couleur.pdf"
target = ROOT / "assets/logo/xili-splash.rgb"
size = (720, 265)

with tempfile.TemporaryDirectory(prefix="xili-logo-") as tmp:
    prefix = Path(tmp) / "logo"
    subprocess.run([
        "pdftoppm", "-f", "1", "-singlefile", "-png", "-r", "440",
        str(source), str(prefix),
    ], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    with Image.open(f"{prefix}.png") as page:
        # Crop the full wordmark from the left, dark-background variant.
        # Coordinates are the first panel's logo bounds on the PDF page,
        # rendered at four times the 110 DPI reference size.
        logo = page.convert("RGB").crop((480, 700, 1620, 1120))
        logo = logo.resize(size, Image.Resampling.LANCZOS)
        target.write_bytes(logo.tobytes())
print(f"{target.relative_to(ROOT)}: {size[0]}x{size[1]} RGB, extrait du PDF")
