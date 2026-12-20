#!/usr/bin/env python3
"""initrd-add.py — ajoute des fichiers à une archive cpio newc existante.

Utilisé pour construire l'initrd de l'ISO de démonstration à partir de
l'initrd de référence (assets/initrd.cpio) en y ajoutant desktop.elf : ainsi
les entrées de test existantes (hello, test_elf, spin, ...) restent disponibles
et le bureau peut être ajouté sans tout reconstruire.

Usage : initrd-add.py SORTIE SOURCE.cpio FICHIER [FICHIER ...]
Le nom d'entrée est le basename de chaque fichier.
"""
import importlib.util
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("mk_initrd", HERE / "mk-initrd.py")
mk_initrd = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(mk_initrd)


def parse(data: bytes):
    """Renvoie [(nom, octets)] en conservant l'ordre et les noms complets."""
    entries = []
    off = 0
    while off + 110 <= len(data):
        if data[off:off + 6] != b"070701":
            break
        filesize = int(data[off + 54:off + 62], 16)
        namesize = int(data[off + 94:off + 102], 16)
        # Le nom commence juste apres l'en-tete de 110 octets ; l'alignement
        # sur 4 s'applique a la DONNEE, pas au nom (cf. mk-initrd.py).
        name_off = off + 110
        name = data[name_off:name_off + namesize].split(b"\x00")[0]
        data_off = (name_off + namesize + 3) & ~3
        entries.append((name.decode(), data[data_off:data_off + filesize]))
        if name.startswith(b"TRAILER!!!"):
            break
        off = (data_off + filesize + 3) & ~3
    return entries


def main(argv):
    if len(argv) < 4:
        print(__doc__.strip(), file=sys.stderr)
        return 2
    out, src = Path(argv[1]), Path(argv[2])
    entries = [(n, d) for n, d in parse(src.read_bytes()) if n != "TRAILER!!!"]
    existing = {name for name, _ in entries}
    for path in argv[3:]:
        p = Path(path)
        if p.name in existing:
            print(f"initrd-add : {p.name} deja present, ignore", file=sys.stderr)
            continue
        entries.append((p.name, p.read_bytes()))
    out.write_bytes(mk_initrd.build_cpio(entries))
    print(f"{out} : {len(entries)} entrees ({out.stat().st_size} octets)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))