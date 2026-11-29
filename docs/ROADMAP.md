# Feuille de route — XILI

Chaque jalon a un **objectif**, des **livrables**, un **test d'acceptation**
et des **risques**. On ne passe au suivant qu'après le test d'acceptation.

Légende : ✅ fait · 🔄 en cours · ⬜ à faire

---

## Vue d'ensemble

| Jalon | Thème | Durée estimée (solo, plein temps) | État |
|---|---|---|---|
| J0 | Cadrage, outillage, CI | 2–3 semaines | ✅ |
| J1 | Boot + console | 1–2 mois | ✅ |
| J2 | Mémoire | 2–4 mois | ✅ |
| J3 | Processus + shell | 3–6 mois | 🔄 |
| J4 | Alpine (userland complet) | 4–8 mois | 🔄 |
| J5 | Réseau | 2–4 mois | 🔄 |
| J6 | Stockage robuste | 2–4 mois | 🔄 |
| J7 | Graphique + compositeur | 6–12 mois | 🔄 |
| J8 | Wine / Windows | 3–6 mois | ⬜ |
| J9 | 32 bits / WoW64 | 2–4 mois | ⬜ |
| J10 | Matériel réel + daily driver | 12–24 mois | ⬜ |

> Les durées sont des ordres de grandeur pour une personne à plein temps.
> Elles ne s'additionnent pas linéairement : certaines phases se chevauchent.

---

## J0 — Cadrage et outillage ✅

**Objectif** : un dépôt qui compile, boote et teste en une commande.

**Livrables**
- Workspace Cargo, noyau `no_std`, zéro dépendance externe.
- `Makefile` : `build`, `iso`, `run`, `test`.
- CI locale : `make test` vérifie un marqueur de boot.
- Documentation de pilotage (`docs/`).

**Test d'acceptation**
```bash
make test   # → "TEST OK"
```

---

## J1 — Boot et console ✅

**Objectif** : passer de GRUB au mode long 64 bits et afficher du texte.

**Livrables**
- `boot.s` : multiboot2, tables de pages 1 Gio, PAE/LME/PG, GDT 64 bits, SSE.
- Console double : UART 16550 (COM1) + VGA texte 80×25.
- Gestion `panic` minimale.
- Affichage du magic multiboot2 et de l'adresse de la MBI.

**Test d'acceptation**
```
J1: noyau charge, mode long actif, console OK.
```

**Limites connues**
- GRUB démarre le noyau en BIOS et sous UEFI. Le chargeur reste GRUB ;
  aucune validation sur matériel réel.

---

## J2 — Mémoire 🔄

**Objectif** : gérer la RAM physique et virtuelle de façon fiable.

**Livrables**
1. ~~Chargeur **UEFI** (Limine ou maison) remplaçant GRUB ; récupération de
   la memory map et du framebuffer.~~ **Partiel** : GRUB UEFI boote (ISO + ESP)
   et le critère d'acceptation UEFI est atteint. La memory map est lue
   (voir livrable 2) ; le chargeur n'est pas encore Limine/maison.
2. ~~Parseur de memory map (UEFI ou E820).~~ **Fait** : lecture de la MBI
   Multiboot2, tags 1 et 6, affichage de la synthèse et du détail.
3. ~~Paging noyau : 4 niveaux, 4 Kio + 2 Mio, higher-half.~~ **Partiel** :
   tables 4 niveaux, identité + higher-half en pages de 2 Mio, avec pages
   de 4 Kio pour les mappings dynamiques. Le noyau est relié et exécuté en
   higher-half (`make test` vérifie l'accès à un symbole higher-half).
4. Allocateur physique bitmap (puis buddy).
5. ~~Allocateur noyau slab (`kmalloc`/`kfree`).~~ **Fait** : free-list first-fit avec
   expansion par pages du physical allocator. 8 pages (32 Kio) réservées à l'init.
   Test J2.5c : allocation/libération de blocs de 32/64/128/256 octets, vérification
   de l'alignement (16), non-chevauchement, réutilisation après free.
6. `mmap`/`munmap`/`mprotect` côté noyau (sans userland).
7. ~~GDT/TSS par CPU, IDT, exceptions (`#PF`, `#GP`, `#DF`), panic handler propre.~~ **Fait** :
   GDT enrichie (code 0x08, données 0x10, TSS 0x18), TSS 64 bits avec
   IST1 pour #DF, IDT 256 entrées avec handlers pour les 32 exceptions.
   Le #PF sur `0xDEAD0000` est intercepté, affiche RIP/CR2/code d'erreur
   et bloque proprement (hlt loop) au lieu de provoquer un triple fault.
8. ~~PIC remappé (J2.6), timer PIT 100 Hz (J2.6), clavier PS/2 (J2.6).~~ **Fait**.
   APIC en entrée J2.8 (SMP) — reporté.
9. ~~Planificateur round-robin (J2.7) : switch de contexte complet entre
   tâches noyau, IRQ timer 100 Hz.~~ **Fait** : J2.7.
10. ~~Sauvegarde complète des 15 GPRs dans irq_common + priorités avec
    aging (anti-starvation).~~ **Fait** : J2.8. Le worker H (prio 0) utilise
    r12 comme sentinelle : '.' = GPRs préservés, '!' = corruption.

11. **Fait (J2.9)** : espace d'adressage PML4 propre par tâche
    userland, higher-half partagé et moitié basse copiée, bascule de
    CR3 aux reprises ring 3. Preuve : deux espaces mappent la même VA
    sur deux pages physiques distinctes (`J2.9: isolation OK` dans
    `make test` et `make test-uefi`).

**Test d'acceptation**
- Le noyau affiche la carte mémoire et la quantité de RAM utilisable.
- Une allocation de 100 Mio réussit puis est libérée.
- Un accès volontaire à une adresse non mappée déclenche un `#PF` géré,
  pas un triple fault.
- Boot sur **QEMU UEFI** (`-bios OVMF` ou `-machine q35`).
- Deux processus peuvent mapper la même adresse virtuelle sur des
  pages physiques différentes sans se voir (`J2.9: isolation OK`).

**Risques**
- Complexité du higher-half et des tables de pages → commencer simple
  (identity map) puis migrer.
- OVMF absent de la machine → prévoir un fallback BIOS.

---

## J3 — Processus, appels système, premier shell 🔄

**Objectif** : exécuter un binaire ELF et obtenir un shell.

**Livrables**
1. `Task`/`Thread`, context switch en assembleur, scheduler round-robin.
2. `syscall`/`sysret` : `MSR_LSTAR`, `MSR_STAR`, `MSR_SFMASK`.
3. Syscalls du sous-ensemble « busybox statique » (voir `ABI.md`, lot A).
4. Chargeur ELF64, pile initiale conforme Linux (`argv`, `envp`, `auxv`).
5. VFS minimal + `initrd` (cpio newc) + `devtmpfs` minimal.
6. `arch_prctl(ARCH_SET_FS)` + TLS.
7. `panic` isolé : un processus fautif meurt, le noyau survit.
8. **Fait (J3.6)** : préemption timer de deux processus ring 3, chacun
   avec sa PML4. Preuve : `J3.6: multitache utilisateur OK` dans
   `make test` / `make test-uefi` (bascules 5→4→5 observées).

**Test d'acceptation**
- `busybox sh` démarre, `ls`, `cat`, `echo` fonctionnent.
- `busybox sh -c 'exit 42'` renvoie 42.
- Un `segfault` utilisateur tue le processus uniquement.
- Deux processus tournent en parallèle (test `yes | head`).

**Risques**
- Layout de la pile initiale (cause n°1 d'échec de `ld.so`).
- `clone` et ses flags.
- `futex` absent à ce stade → pas de threads, c'est acceptable.

---

## J4 — Alpine, userland complet 🔄

**Objectif** : faire tourner un vrai userland Linux.

**Livrables**
1. `ld-musl-x86_64.so.1`, `PT_INTERP`, `AT_BASE`, `AT_PHDR`. ⬜
2. `futex` complet, `epoll`, `eventfd`, `signalfd`, `timerfd`. ⬜
3. `/proc` minimal (`self/maps`, `self/exe`, `self/fd`, `stat`, `meminfo`). 🔄
   `getdents64` + liste `/proc` et `/dev` faits (J4-A).
4. `/dev` (null, zero, random, tty), `devpts` (PTY). 🔄
   `/dev` liste ; `devpts` absent.
5. `memfd_create`, mémoire partagée, `SCM_RIGHTS`. ⬜
6. `ioctl` TTY (`TCGETS`, `TCSETS`, `TIOCGWINSZ`). ⬜
7. Image Alpine montée en `initrd` ou sur disque. ⬜
8. **Partiel (J4-D)** : BusyBox statique lit un fichier ext2 réel
   (`cat /hello.txt`) et exécute `sh -c` (builtin `echo`). Portes :
   `make test-alpine` + `make test-busybox`. `ls` abort encore dans
   BusyBox (à corriger).

**J4-A (2026-11-05) — syscalls manquants** ✅
- `lseek` (SEEK_SET/CUR/END), `getdents64` (`struct linux_dirent64`),
  `mprotect`, `munmap`, `uname` (6 × 65 octets).
- `sys_mmap` refondu : `MAP_ANONYMOUS`, `MAP_PRIVATE`, `MAP_FIXED`,
  `PROT_*`, adresse `MMAP_BASE` si `addr=0`, copie de fichier si `fd>=0`.
- `paging::translate` + `paging::unmap_page`.
- `vfs::readdir` + `init_dir_entries` ; `vfs::read_fd_all`.
- Bugs corriges : `initrd.rs` (alignement du nom), `mk-initrd.py`
  (padding absolu), `sys_openat` (VFS avant initrd), `lookup`
  (`proc`/`dev` racines), `user_buf_ok` (limite 4 Gio → 128 Tio).
- Sonde : `make test-j4a PROBE=probe_j4a.elf PROBE_MARKER="probe_j4a: OK"`.

**J4-B (2026-11-05) — interpréteur, futex, TTY, signaux** ✅
- `PT_INTERP` : `load_elf` lit le segment, `ElfInfo` porte `interp_name`
  et `load_base`, `build_stack` écrit `AT_BASE`. Le noyau démarre sur
  l'entrée de ld-musl. `sys_execve` et `run_initrd_elf` partagent
  `load_from_initrd`.
- `futex` : WAIT/WAKE/WAIT_BITSET/WAKE_BITSET (attente coopérative,
  `-EAGAIN` si la valeur correspond — musl réessaie).
- `ioctl` : TCGETS (termios 60 o), TCSETS, TIOCGWINSZ (80×24).
- Signaux : `rt_sigaction`, `rt_sigprocmask`, `kill`, `tgkill`.
  `getrandom`, `memfd_create`.
- `/proc/self/maps` au format Linux réel.
- Sonde : `make test-j4a PROBE=probe_j4b.elf PROBE_MARKER="probe_j4b: OK"`.

**J5-A (2026-11-06) — virtio-net + ping** ✅
- Driver virtio-net legacy (BAR0 I/O), queues RX/TX, ARP, ping ICMP
  (10.0.2.2, passerelle QEMU user networking). `make test-net` OK,
  `J5.3: ping OK`.

**J5-B (2026-11-07) — sockets UDP minimaux** ✅
- `socket/bind/connect/sendto/recvfrom` AF_INET/SOCK_DGRAM (ARP,
  checksum IP, UDP checksum 0, démux RX sur port lié).
- Sonde : QEMU `-netdev user + virtio-net`, `probe_j5.elf` ->
  `probe_j5: OK` (sendto 10.0.2.2:53, recvfrom EAGAIN).
- Reste J5 : TCP/IP complet (STREAM, connect/accept), DHCP/DNS,
  TLS/`curl`, `apk` réel.

**J5-C (2026-11-07) — TCP client minimal** ✅
- Client TCP synchrone (connect/send/recv/close) sur TCB global, handshake
  SYN/SYN-ACK/ACK, checksum TCP (pseudo-en-tête) corrigé.
- Marqueur : `J5.4: TCP OK` (HTTP GET vers la passerelle, port 8080).
- Reste : serveur (listen/accept), fenêtre/retransmission, exposition à userland.

**J5-D (2026-11-07) — DNS client minimal** ✅
- Résolution A via 10.0.2.3 (QEMU user net), parsing de la réponse.
- Marqueur : `J5.5: DNS OK` (example.com -> IP).
- Reste : cache, DHCP (IP statique conservée).

**J4.2 (2026-11-09) — execve depuis le disque ext2** ✅
- `run_ext2_elf_static(ino, name, ...)` : lecture d'un ELF depuis un inode
  ext2 via `phys::alloc_page` (identity-mapped), chargement avec
  `elf::load_elf`, exécution via `entry_ring3`. Validé avec hello.elf
  (inode 192) sur une image ext2 préparée avec debugfs :
  `J4.2: execve depuis ext2 OK` + `Hello from user program!`.
- Prochaine étape pour clôturer J4 : monter le rootfs Alpine comme racine
  (fusion /proc et /dev déjà en mémoire) et lancer /bin/busybox (musl
  dynamique, PT_INTERP déjà géré).

**J4-D (2026-11-06) — attente, clone, /proc, /dev** ✅
- `epoll_create1/ctl/wait/pwait`, `eventfd2`, `signalfd4`, `timerfd_*`
  (objets VFS dédiés, ticks virtuels), `clone` (= fork sans THREAD).
- `/proc/self/{stat,status,cmdline}`, exe réel, `/dev/{urandom,ptmx,
  console,pts,pts/0}`, `MAX_FD` 8 -> 64.
- Sonde : `make test-j4a PROBE=probe_j4d.elf PROBE_MARKER="probe_j4d: OK"`
  (D1 eventfd+epoll, D2 timerfd, D3 signalfd, D4 clone, D5 proc, D6 rand).
- Reste pour clôturer J4 : image Alpine + `apk` (réseau J5),
  `SCM_RIGHTS`/`AF_UNIX`, `devpts` PTY, COW.

**J4-C (2026-11-06) — fork coopératif** ✅
- Switch au retour de syscall (pas par scheduler timer) : contexte GPR
  copié par processus (`CTXS`), `wait4` suspend le parent et charge
  l'enfant, `sys_exit` marque zombie et recharge le parent
  (RAX = pid enfant, `wstatus` = code<<8). Round-robin générique sur les
  autres syscalls. `is_user` exclu de l'élection timer, `create_task`
  borné à `MAX_TASKS`, `wait4`/`kill` comparent le vrai `pid`.
- L'enfant reçoit sa propre pile userland (copie 4 Kio du RSP parent,
  RSP ajusté) — sinon parent/enfant partagent la pile et s'écrasent
  l'adresse de retour. Même espace virtuel (pas de COW), 2 piles enfant.
- Sondes : `make test-j4a PROBE=probe_fork.elf PROBE_MARKER="F3: wait4 OK"`,
  `make test-j4a PROBE=probe_fork2.elf PROBE_MARKER="P2: enfant"`.

**Test d'acceptation**
- `apk update` puis `apk add bash vim python3` réussissent (réseau en J5,
  donc d'abord depuis un cache local).
- `bash`, `vim`, `python3 -c 'print(1+1)'` fonctionnent.
- `ps`, `top` lisent `/proc`.

**Risques**
- `futex` : cœur de pthreads, très subtil (PI, ROBUST, BITSET).
- `ioctl` TTY : semaines de travail si mal abordé.

---

## J5 — Réseau 🔄

**Objectif** : connecter l'OS.

**Livrables**
1. virtio-net (QEMU), puis e1000.
2. Sockets BSD (`AF_INET`, `AF_UNIX`), `sendmsg`/`recvmsg`.
3. Pile TCP/IP : d'abord **lwIP** intégré, puis pile maison si nécessaire.
4. DNS (`/etc/resolv.conf`), DHCP.
5. `apk update` réel, `ssh`, `curl`.

**Test d'acceptation**
- `ping 1.1.1.1`, `curl https://example.com` (TLS via mbedTLS/OpenSSL).
- `apk update` depuis un dépôt distant.
- `ssh` vers une machine externe.

**Risques**
- Performance de la pile → commencer par lwIP.
- TLS et certificats → réutiliser, ne pas réécrire.

---

## J6 — Stockage robuste 🔄

**J6-A (2026-11-07) — IDE + ext2 lecture** ✅
- Driver IDE legacy (READ/WRITE SECTORS, détection 0xFF), ext2 lecture
  (superblock, inodes, répertoires, fichiers directs + indirect simple).
- Câblage boot J6.0/J6.1/J6.2 + cible `make test-storage`
  (image 16 Mio, hello.txt -> contenu lu au boot).
- Reste : ext4, snapshots, swap (lecture AHCI validée en J6-E).

**J6-B (2026-11-07) — AHCI init + fsync** ✅
- AHCI câblé au boot (J6.3) : ich9-ahci détecté (SSTS/SIG), CLB/FIS OK.
- `fsync`/`fdatasync`/`sync` -> 0 (écritures synchrones directes).
- Tampons ext2 en statiques (fix stack overflow noyau).
- Reste : ext4, snapshots, swap (lecture AHCI validée en J6-E).

**J6-C (2026-11-07) — ext2 écriture persistante** ✅
- `create_file` câblé au boot : inode + blocs alloués (bitmaps),
  entrée répertoire, relecture OK, persistance après reboot (debugfs).
- Tampons ext2 factorisés (scratch partagés, seuil BSS noyau).
- AHCI : lecture DMA validée en J6-E (auparavant init seulement).
- Reste : ext4, snapshots, swap.

**J6-D (2026-11-16) — lecture ext2 via VFS** ✅
- `vfs::lookup` résout les chemins ext2 et retourne des fichiers/répertoires;
  `read` et `lseek` lisent les fichiers par inode, avec offset et indirect
  simple. `getdents64` énumère maintenant les entrées ext2 et conserve le
  curseur du descripteur. `make test-storage` vérifie lecture et découverte de
  `/hello.txt` à la racine.
- `vfs::mount_ext2_root` sélectionne explicitement ext2 comme racine VFS après
  son initialisation; l'initrd sert de repli pour les chemins absents.
- Diagnostic QEMU : LLD publiait `_kend` au début du BSS; l'allocateur pouvait
  donc allouer les pages du noyau. Les bornes BSS utilisent maintenant
  `ADDR(.bss)` et `SIZEOF(.bss)`; le démarrage et le test stockage passent.
- Permissions et gestion complète des erreurs disque restent à faire; les
  écritures sont traitées par le chemin J6-C.

**J6-E (2026-11-29) — lecture DMA AHCI (SATA) bout en bout** ✅
- `make test-ahci` : QEMU `ich9-ahci` + disque attaché au port 0, image dont
  le secteur 0 contient `XILI-AHCI-OK`. Le noyau lit le secteur via une
  commande `READ DMA EXT` et renvoie les octets exacts (`J6.5`).
- Trois corrections dans `storage/ahci.rs` : Register FIS H2D conforme (bit
  device en byte 7, LBA 24..47 en 8..10, compteur en 12..13), buffers DMA
  alloués sous 1 Gio (`alloc_page_low`) et attente de `FR` avant `ST`. Le bit
  bus master PCI est aussi forcé (`cmd | 0x07`).
- Le pilote reste derrière `--features ahci-driver` ; le build par défaut
  garde l'IDE legacy. NVMe, écriture AHCI et matériel réel restent à faire.

**J4-E (2026-11-16) — démarrage de BusyBox `sh`** 🟡
- `make test-busybox` lance `busybox sh -c 'echo XILI_BUSYBOX_SH_OK'`;
  le shell et son builtin `echo` passent dans QEMU.
- La pile ELF fournit une paire `AT_NULL` correcte et `AT_RANDOM`; l'ancien
  auxv était décalé et faisait planter le démarrage du shell.
- Reste à valider `exit`, `ls`/`cat` et le mode interactif avec les syscalls
  et les fichiers du VFS.


**Objectif** : ne pas perdre de données.

**Livrables**
1. AHCI (SATA), NVMe.
2. ext2 lecture/écriture, puis ext4 (extents, journal).
3. Cache de pages, écriture différée, `fsync` correct.
4. FS copy-on-write + checksums (design maison ou inspiration Btrfs/ZFS).
5. Snapshots, `fsck` minimal.
6. Swap.

**Test d'acceptation**
- Installation sur disque, redémarrage, données intactes.
- Coupure brutale (`kill -9` de QEMU) → `fsck` répare, pas de corruption.
- `dd` + `sync` + reboot → checksums valides.

**Risques**
- La corruption de données est le pire scénario : tests intensifs.

---

## J7 — Graphique et compositeur 🔄

**Objectif** : un bureau fluide.

**Livrables**
1. DRM/KMS : modesetting, framebuffer, curseur matériel.
2. evdev (clavier, souris, touchpad).
   ~~Contrôleur PS/2 initialisé (self-test 8042, détection clavier/souris,
   IRQ12 démasquée).~~ **Fait** (J7-B1, 2026-11-08) : `ps2::init()` complet,
   gates J7.2/J7.3 BIOS + UEFI. Le no-op de `76172ca`..`29b79c0` masquait
   un bug du chargeur ELF (débordement du BSS sur la table de pages),
   pas un problème PS/2 — corrigé.
   ~~Reste : evdev, curseur en mode graphique.~~
   **Curseur logiciel en mode graphique — fait** (J7-B2, 2026-11-14) :
   `fb::cursor_init/move/ready` câblé sur IRQ12 → `ps2::mouse_byte` →
   `fb::cursor_move`, l'IRQ12 servie en anneau 3 (IF=1) sans préemption.
   **Preuve** : 156 pixels différents entre deux `screendump` après
   injections de mouvements souris via QMP, bbox `x 512..603 / y 384..442`
   (+80/+40, curseur 12×19), 0 exception, reproductible.
   Cause racine de l'octet parasite : IRQ12 *spurious* (le 8259 arme sa
   demande à l'ACK `0xFA`, IRQ12 encore masqué ; au `unmask` le tampon de
   sortie est vide → lecture de la valeur périmée `0xFA`, qui décalait le
   regroupement des paquets en 3). Corrigé par une garde OBF/AUX sur le
   statut `0x64` avant toute lecture de `0x60` (+ drain dans `ps2::init`).
   **Lecture evdev en anneau 3 — faite** (J7-D, 2026-11-20) :
   `/dev/input/event11` (clavier) et `event12` (souris) lisibles depuis
   un programme utilisateur (openat/read/close), prouvé par
   `python3 tools/test-j7d.py` -> `TEST J7.3 OK`. Race timer #GP corrigée
   (cli/sti autour de create_task + register_user_task / sys_fork).
   Reste : filtrage/touchpad, Wayland, Mesa.
   **Mini-compositeur / protocole /dev/wm — fait** (J7.4, 2026-11-29) :
   `wm::create_window`, `draw_fill`, `focus_window`, `paint` et le nœud
   `/dev/wm` (minor 100) sont implémentés dans `vfs.rs`. Le programme
   userland `tools/wm_demo.s` crée une fenêtre, lit son id, remplit la
   surface, interroge POLL puis quitte.
   **Preuve** : `make test-wm` → `TEST OK — J7.4 /dev/wm (fenetre +
   DRAW_FILL + POLL + QUIT)` (boot UEFI/OVMF, framebuffer GOP actif).
   Reste : vsync, triple buffering, animations, redimensionnement,
   routage des événements souris/clavier, Wayland.
3. Compositeur maison (animations côté serveur, vsync, triple buffering).
4. Wayland (protocole) + toolkit (GTK/Qt ou maison).
5. Mesa : `llvmpipe` d'abord, puis pilote GPU Intel/AMD.
6. `dma-buf`, `memfd`, zéro-copie.

**Test d'acceptation**
- Bureau avec fenêtres, redimensionnement, animations à 60 fps.
- `weston-info` / client Wayland de test fonctionne.
- Lecture vidéo sans déchirure.

**Risques**
- **Le pilote GPU est le chantier le plus long du projet.**
- Sans GPU : llvmpipe fonctionne mais lent.

---

## J8 — Compatibilité Windows (Wine) ⬜

**Objectif** : lancer une application Windows.

**Livrables**
1. `mmap` complet (`MAP_FIXED`, `PROT_EXEC`, `MAP_NORESERVE`).
2. `futex`, `epoll`, `signalfd`, `eventfd` durcis.
3. `/proc/self/maps` fidèle.
4. Wine compilé/porté, `wineboot` fonctionnel.
5. DXVK + VKD3D (Vulkan via Mesa).
6. `wineserver` (sockets Unix, mémoire partagée).

**Test d'acceptation**
- `notepad.exe` s'ouvre.
- Une application Win32 simple (7-Zip, PuTTY) fonctionne.
- Un jeu DirectX 9/11 tourne via DXVK (avec GPU).

**Risques**
- Wine est un intégrateur impitoyable : il révèle chaque bug d'ABI.
- Sans GPU, les jeux sont injouables.

---

## J9 — 32 bits / WoW64 ⬜

**Objectif** : exécuter les applications Windows 32 bits.

**Livrables**
1. Support IA32 : `int 0x80`, ELF32, GDT/TSS 32 bits, `vsyscall` émulé.
2. `IA32_EMULATION` : compatibilité des structures (`stat`, `timespec`).
3. Wine WoW64 (mode 32-sur-64 ou side-by-side).

**Test d'acceptation**
- Un binaire ELF 32 bits tourne.
- Une application Windows 32 bits tourne via Wine.

**Risques**
- Les structures 32 bits diffèrent : source classique de bugs silencieux.

---

## J10 — Matériel réel et daily driver ⬜

**Objectif** : utiliser l'OS tous les jours sur une machine.

**Livrables**
1. ACPI complet : veille, réveil, batterie, thermique.
2. Audio HDA, USB (clavier/souris/stockage).
3. Wi-Fi (puce choisie explicitement).
4. Installateur, partitionnement, bootloader UEFI signé.
5. Mises à jour A/B atomiques + rollback.
6. Gestionnaire de paquets, dépôt, signatures.
7. Sauvegardes, snapshots, restauration.

**Test d'acceptation**
- 30 jours d'usage principal sans revenir à un autre OS.
- Veille/réveil fiables, audio, Wi-Fi, mises à jour sans casse.

**Risques**
- Support matériel : puits sans fond. **Une machine cible, pas « tous les PC ».**

---

## Risques majeurs du projet

| Risque | Impact | Mitigation |
|---|---|---|
| Pilote GPU | Bloque J7 et J8 | Choisir une puce Intel/AMD bien documentée ; llvmpipe en attendant |
| `futex`/`clone` | Bloque threads et Wine | Implémenter tôt, tester avec LTP |
| Layout de pile initiale | `ld.so` ne démarre pas | Comparer avec `strace`/Linux, tests unitaires |
| Support matériel | Projet sans fin | Une machine, un chipset, un GPU |
| Motivation | Abandon | Jalons courts, `make test` toujours vert, devlog |
| Dérive de l'ABI | Portage massif | `ABI.md` comme contrat, LTP en CI |

---

## Définition de « terminé » pour un jalon

1. Le code compile sans warning.
2. `make test` passe.
3. Le test d'acceptation du jalon passe, documenté dans `docs/`.
4. Aucune régression sur les jalons précédents.
5. Une note de 5 lignes dans `docs/JOURNAL.md` (ce qui marche, ce qui reste).
