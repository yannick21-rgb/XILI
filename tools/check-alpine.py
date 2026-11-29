#!/usr/bin/env python3
"""Vérifie la sortie du userland BusyBox, après le passage en ring 3.

Le noyau imprime lui-même « hello from ext2 disk » au boot (J6.3) :
une recherche sur tout le log donne un faux positif. On ne considère
que le texte produit APRÈS « execution en R3 via iretq... ».
"""

import sys
from pathlib import Path

MARKER = b"execution en R3 via iretq..."
EXPECTED = {
    "cat": b"hello from ext2 disk",
    "ls": b"hello.txt",
}


def main() -> int:
    log = Path(sys.argv[1])
    cmd = sys.argv[2]
    data = log.read_bytes()
    pos = data.find(MARKER)
    if pos < 0:
        print(f"TEST ECHEC — {cmd}: pas de passage en ring 3")
        return 1
    tail = data[pos + len(MARKER):]
    needle = EXPECTED[cmd]
    if needle not in tail:
        print(f"TEST ECHEC — {cmd}: « {needle.decode()} » absent de la sortie userland")
        print(tail.decode("latin1")[-800:])
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
