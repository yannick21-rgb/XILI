#!/usr/bin/env python3
"""Build a test initrd bundling busybox + small text files for ls/cat probes."""
import os
import subprocess
import sys

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
PROJECT_ROOT = os.path.dirname(SCRIPT_DIR)
TOOLS = os.path.join(PROJECT_ROOT, "tools")
XILI_ASSETS = os.path.join(PROJECT_ROOT, "assets")

# Fichiers sources (sur la machine hôte) : hello.txt et greeting.txt.
SRC_DIR = "/tmp/xili-lscat-src"
HELLO_FILE = os.path.join(SRC_DIR, "hello.txt")
GREETING_FILE = os.path.join(SRC_DIR, "greeting.txt")


def main(argv=None):
    out = os.path.abspath(argv[1] if argv else os.path.join(TOOLS, "xili-test-initrd.cpio"))
    os.makedirs(os.path.dirname(out), exist_ok=True)

    files = [
        ("busybox", os.path.join(XILI_ASSETS, "busybox")),
        ("hello.txt", HELLO_FILE),
        ("greeting.txt", GREETING_FILE),
    ]
    subprocess.run(
        [sys.executable, os.path.join(SCRIPT_DIR, "mk-initrd.py"), out] + [p for _, p in files],
        check=True,
    )
    print("initrd de test ecrit :", out)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
