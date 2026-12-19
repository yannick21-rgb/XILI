#!/usr/bin/env python3
"""Preuve J7-B2 : le curseur logiciel bouge-t-il ?

Boot QEMU (UEFI) -> screendump A -> injection de mouvements souris via QMP
-> screendump B -> comparaison pixel a pixel (bbox + nombre de pixels differents).
"""
import json
import os
import socket
import subprocess
import sys
import time

REPO = sys.argv[1] if len(sys.argv) > 1 else "/home/jhpy/XILI"
ISO = os.path.join(REPO, "xili-uefi.iso")
SERIAL = "/tmp/xili-cursor-serial.log"
MON = "/tmp/xili-cursor-mon.sock"
QMP = "/tmp/xili-cursor-qmp.sock"
DUMP_A = "/tmp/xili-cursor-a.ppm"
DUMP_B = "/tmp/xili-cursor-b.ppm"
OVMF_CODE = "/usr/share/OVMF/OVMF_CODE_4M.fd"
OVMF_VARS = "/usr/share/OVMF/OVMF_VARS_4M.fd"

MOVES = 4      # nombre d'injections
DX = 20        # pixels par injection
DY = 10


def sock_connect(path, timeout=10):
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.settimeout(timeout)
    s.connect(path)
    return s


class Qmp:
    def __init__(self, path):
        self.s = sock_connect(path)
        self.buf = b""
        self._read()          # greeting
        self.cmd("qmp_capabilities")

    def _read(self):
        while True:
            nl = self.buf.find(b"\n")
            if nl >= 0:
                line = self.buf[:nl]
                self.buf = self.buf[nl + 1:]
                if line.strip():
                    return json.loads(line)
            else:
                chunk = self.s.recv(65536)
                if not chunk:
                    raise EOFError("QMP closed")
                self.buf += chunk

    def cmd(self, name, **args):
        req = {"execute": name}
        if args:
            req["arguments"] = args
        self.s.sendall((json.dumps(req) + "\n").encode())
        while True:
            r = self._read()
            if "return" in r or "error" in r:
                return r


class Hmp:
    def __init__(self, path):
        self.s = sock_connect(path)

    def cmd(self, line):
        self.s.sendall((line + "\n").encode())
        time.sleep(0.6)
        try:
            self.s.settimeout(0.5)
            return self.s.recv(65536).decode(errors="replace")
        except socket.timeout:
            return ""


def wait_for(text, path, timeout=90):
    end = time.time() + timeout
    while time.time() < end:
        try:
            with open(path, "rb") as f:
                data = f.read()
            if text.encode() in data:
                return True
        except OSError:
            pass
        time.sleep(0.3)
    return False


def main():
    for p in (MON, QMP, SERIAL, DUMP_A, DUMP_B):
        try:
            os.unlink(p)
        except OSError:
            pass
    subprocess.run(["cp", OVMF_VARS, os.path.join(REPO, "ovmf-vars.fd")], check=True)

    cmd = [
        "qemu-system-x86_64", "-machine", "q35",
        "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={OVMF_CODE}",
        "-drive", f"if=pflash,format=raw,unit=1,file={os.path.join(REPO, 'ovmf-vars.fd')}",
        "-cdrom", ISO, "-m", "512M", "-display", "none",
        "-serial", f"file:{SERIAL}",
        "-chardev", f"socket,id=mon0,path={MON},server=on,wait=off",
        "-mon", "chardev=mon0,mode=readline",
        "-qmp", f"unix:{QMP},server=on,wait=off",
        "-no-reboot",
    ]
    qemu = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)

    try:
        if not wait_for("shell pret", SERIAL, 90):
            print("ECHEC: pas de 'shell pret' dans le log serie")
            try:
                print("QEMU out:", qemu.stdout.read(4000))
            except Exception:
                pass
            try:
                with open(SERIAL, "rb") as f:
                    print(f.read().decode(errors="replace")[-3000:])
            except OSError:
                pass
            return 2
        time.sleep(2.0)

        hmp = Hmp(MON)
        qmp = Qmp(QMP)

        hmp.cmd(f"screendump {DUMP_A}")
        time.sleep(1.0)

        for _ in range(MOVES):
            qmp.cmd("input-send-event", events=[
                {"type": "rel", "data": {"axis": "x", "value": DX}},
                {"type": "rel", "data": {"axis": "y", "value": DY}},
            ])
            time.sleep(0.3)

        time.sleep(1.5)
        hmp.cmd(f"screendump {DUMP_B}")
        time.sleep(1.5)
    finally:
        time.sleep(0.5)
        qemu.terminate()
        try:
            qemu.wait(timeout=5)
        except subprocess.TimeoutExpired:
            qemu.kill()

    from PIL import Image
    a = Image.open(DUMP_A).convert("RGB")
    b = Image.open(DUMP_B).convert("RGB")
    if a.size != b.size:
        print("ECHEC: tailles differentes", a.size, b.size)
        return 2
    pa, pb = a.load(), b.load()
    w, h = a.size
    xs, ys, n = [], [], 0
    for y in range(h):
        for x in range(w):
            if pa[x, y] != pb[x, y]:
                n += 1
                xs.append(x)
                ys.append(y)

    print(f"taille ecran : {w}x{h}")
    print(f"pixels differents : {n}")
    if n:
        print(f"bbox x {min(xs)}..{max(xs)}  y {min(ys)}..{max(ys)}")
    with open(SERIAL, "rb") as f:
        log = f.read().decode(errors="replace")
    # Fin du log : on ignore les rafales de marqueurs de tick ("T") et on
    # ne garde que les lignes utiles (marqueurs de jalon, exceptions).
    useful = [l for l in log.splitlines()
              if l.strip() and set(l.strip()) != {"T"}]
    print("---- log (marqueurs) ----")
    for line in useful[-12:]:
        print("  " + line[:120])
    if "EXCEPTION" in log:
        print("!! EXCEPTION detectee dans le log")
    if n == 0:
        print("ECHEC: aucun pixel change -> le curseur n'a pas bouge")
        return 1

    # Le bureau peut déplacer/warp le pointeur au premier événement et
    # laisser une trace de l'ancienne position : on raisonne en composants
    # connexes. Le curseur doit avoir une copie à la position finale attendue
    # (centre + delta) et l'ancienne doit avoir disparu (au moins un autre
    # composant).
    diff_set = {(x, y) for y in range(h) for x in range(w) if pa[x, y] != pb[x, y]}
    comps = []
    while diff_set:
        sx, sy = diff_set.pop()
        stack = [(sx, sy)]
        minx = maxx = sx
        miny = maxy = sy
        n = 0
        while stack:
            x, y = stack.pop()
            n += 1
            minx = min(minx, x); maxx = max(maxx, x)
            miny = min(miny, y); maxy = max(maxy, y)
            for nx, ny in ((x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)):
                if (nx, ny) in diff_set:
                    diff_set.remove((nx, ny))
                    stack.append((nx, ny))
        comps.append((n, minx, miny, maxx, maxy))
    comps.sort(reverse=True)
    print(f"composants (n, x0, y0, x1, y1) : {comps[:5]}")

    cx, cy = w // 2, h // 2
    exp_x0, exp_y0 = cx + MOVES * DX, cy + MOVES * DY
    new_ok = any(
        abs(minx - exp_x0) <= 2 and abs(miny - exp_y0) <= 2 and 40 <= n <= 200
        for n, minx, miny, _x1, _y1 in comps
    )
    moved = len(comps) >= 2
    print(f"bbox attendue (nouveau curseur) : x {exp_x0}..{exp_x0 + 11}  "
          f"y {exp_y0}..{exp_y0 + 18}")
    if not (new_ok and moved):
        print("ECHEC: le curseur n'est pas a la position attendue ou "
              "l'ancienne position n'a pas disparu")
        return 1
    print("OK: le curseur a bouge (+%d/+%d) et l'ancienne position a disparu"
          % (MOVES * DX, MOVES * DY))
    return 0


if __name__ == "__main__":
    sys.exit(main())
