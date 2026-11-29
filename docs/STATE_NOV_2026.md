# État de XILI — 2026-11-20 (vérifié sur la machine)

## Ce que les commandes ont réellement renvoyé

- `cargo check -p kernel` → **EXIT 0** (18 avertissements de compilation, aucune erreur). Le code compilé inclut le module J7.3 `input/` et l'intégration PS/2.
- `make iso` → **EXIT 0** ; xorriso produit `xili.iso` (6322 sectors, 602 fichiers ajoutés).
- `make test` → **TEST OK — BIOS (J1 + J2.3 + ... + J7.2/J7.3)**. C'est le critère d'acceptation complet : clavier ET souris PS/2 détectés, init PS/2 effectuée, "J7.2: PS/2 init end", pas de panic.

## Où on en est (vrai)

| Jalon | État | Preuve |
|---|---|---|
| J0 Cadrage/outillage | ✅ | `make test` peut s'exécuter |
| J1 Boot + console | ✅ | "J1: noyau charge", mode long actif |
| J2 Mémoire | ✅ | paging higher-half, phys bitmap, slab, IDT/TSS/PIC/PIT/planif |
| J3 Processus/shell | ✅ | chargement shell.elf, "J4: shell pret", "Hello from user program" |
| J4 Userland | 🔄 | busybox smoke validé (test-busybox), glibc/Android pas encore |
| J5 Réseau | ✅ partiel | virtio-net détecté, serveur TCP, pas de stack utilisateur |
| J6 Stockage | ✅ | IDE + ext2 root mount, lookup/reads/getdents64, écriture persistante, lecture DMA AHCI port 0 (`make test-ahci`, `J6.5`) |
|| J7 Graphique + entrée | 🔄 J7.2/J7.3/J7.4 **faits & vérifiés** | `make test` (PS/2 OK) + `python3 tools/test-j7d.py` **TEST J7.3 OK** (évdev depuis userland) + `make test-wm` **TEST OK — J7.4** (fenêtre + draw_fill + POLL + QUIT via /dev/wm). J7.5+ (vsync, animations, Wayland) en cours |
| J8 Wine/Windows | ⬜ | pas commencé (mmap + futex + Wine à faire) |
| J9 32 bits/WoW64 | ⬜ | pas commencé |
| J10 Matériel réel | ⬜ | pas commencé |

## Ce qui a été fait récemment (onglet courant)

|- **J7.3 (évdev) validé** : `python3 tools/test-j7d.py` → **TEST J7.3 OK**.
  - Le noyau enregistre clavier+souris depuis le boot (`kernel/src/input/mod.rs`,
    `kernel/src/input/evdev.rs`); `irq.rs` délègue clavier/souris vers
    `push_key_event`/`push_mouse_event`.
  - `tools/probe_j7d` (asm x86-64) : `open(257)` `/dev/input/event11` & `event12`,
    `fcntl(F_SETFL, O_NONBLOCK)`, boucle `MAX_LOOPS` lectures non-bloquantes,
    imprime `probe_j7d: OK`, `keyboard: N`, `mouse: M` (exit code 0).

- **J6.5 (AHCI) validé** : `make test-ahci` → `TEST OK — J6.5 AHCI lecture DMA (SATA port 0)`, secteur 0 relu exactement (`XILI-AHCI-OK`). FIS H2D corrigée, buffers DMA sous 1 Gio, attente `FR` avant `ST`.

- **J7.4 (mini-compositeur) validé** : `make test-wm` → `TEST OK — J7.4 /dev/wm (fenetre + DRAW_FILL + POLL + QUIT)`.
  - `/dev/wm` (minor 100) implémente CREATE_WINDOW / DRAW_FILL / FOCUS / POLL / QUIT ; l'id de fenêtre est renvoyé au userland sur 4 octets.
  - `tools/wm_demo.s` (NASM) ouvre le nœud via `openat`, crée une fenêtre 20×20, remplit sa surface, interroge POLL, quitte, et imprime `wm_demo: OK`.
  - `vfs::lookup()` accepte désormais les chemins absolus `/dev/...` (avant : seulement `dev/...`) ; `SYS_open` restant ENOSYS, le demo utilise `openat(257)`.
  - Gate lancée en UEFI/OVMF : le boot BIOS n'expose pas de framebuffer graphique (mode texte), ce qui faisait rejeter les fenêtres par `fb::width()=0`.
  - Reste : vsync, triple buffering, animations, redimensionnement, routage souris/clavier vers la fenêtre focalisée.

## Ce manque quand même (pour un OS utilisable)

- Userland Unix complet (glibc/Android binfmt), pas d'image Alpine validée.
- Mémoire isolation / protection / signaux / futex / threads.
- Réseau réel (sockets utilisateur, DNS, TLS).
- Permissions disques, NVMe, écriture AHCI, erreurs E/S complètes.
- Compositeur, fenêtres, événements clavier/souris → **J7.4 à 7.x**.
- USB, ACPI, audio, Wi-Fi, matériel réel (aucun test sur du vrai matériel).
- Wine pour J8 (chargeur PE ≠ Wine), 32 bits pour J9.

## Prochaines étapes — plan (court)

1. **J7.4+ : compositeur + fenêtres.** L'entrée évdev est validée (test-j7d.py);
   à partir de là, compositeur maison, vsync, triple buffering, fenêtres.
2. **J7.5+ : fenêtres et événements clavier/souris**, le bureau minimal.
3. **Stabiliser mémoire/processus/signaux/fichiers et sockets** avant J8.
4. **J8 Wine.** `mmap` + futex + epoll + signalfd + eventfd → Wine/DXVK/VKD3D.
5. **Matériel réel (J10).** USB, ACPI, audio, Wi-Fi, QEMU d'installation.

## Commandes de vérification quotidienne

- `make test` — passe (bien sûr, le critère le plus important).
- `cargo check -p kernel` — compile vite.
- `make test-storage` / `make test-net` / `make test-busybox` / `make test-ahci` / `make test-alpine` / `make test-wm` — sous-tests par domaine.
- `make test-j7-cursor` — preuve du curseur (screendump + QMP).

## Remarques

- Le dépôt n'est pas un état de marché : plusieurs fichiers sont `??` (onglet `input/`, `build.rs`, `pe.rs`, outils `probe_j7d.*`, `AUTOMATION.md`, etc.) — ce sont des travaux J7.3 en cours non encore validés/commits.
- 148 avertissements Rust restants; ceux-ci sont des avertissements, pas des pannes.
