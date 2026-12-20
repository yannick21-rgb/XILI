#!/usr/bin/env python3
"""Extrait l'emblème XILI à 24 px pour la barre haute (DESIGN.md §4.5.1).

Source : assets/logo/xili-splash.rgb (720x265), lui-même extrait du PDF
approuvé par tools/mk-splash.py. Le bbox de la marque dans le splash a été
mesuré : aire de encre x=24..231, y=27..234 (carré 208x208 — les deux
disques + le ruban en S). La plaque (carré encre arrondi) est déjà cuite
dans le fond du splash : la recadrer restitue la plaque telle quelle.
"""
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "assets/logo/xili-splash.rgb"
TARGET = ROOT / "assets/logo/xili-embleme.rgb"
SRC_SIZE = (720, 265)
BOX = (24, 27, 232, 235)   # bbox mesurée de la marque dans le splash
OUT = (24, 24)             # taille minimale validée (§4.5.1)

img = Image.frombytes("RGB", SRC_SIZE, SOURCE.read_bytes())
emblem = img.crop(BOX).resize(OUT, Image.Resampling.LANCZOS)
TARGET.write_bytes(emblem.tobytes())
print(f"{TARGET.relative_to(ROOT)}: {OUT[0]}x{OUT[1]} RGB, crop {BOX} du splash")
