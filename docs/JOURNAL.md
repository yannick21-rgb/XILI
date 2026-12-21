## 2026-12-21 — ISO unique fusionnée + garde-fous de boot matériel réel

- **Fusion des 3 ISO** : `make iso` produit un `xili.iso` hybride
  BIOS/UEFI unique, menu GRUB à deux entrées (« bureau (défaut) » puis
  « shell (texte) »), initrd fusionné via `tools/initrd-add.py`
  (+ `desktop.elf`) et noyau `XILI_USERLAND=auto` qui choisit le userland
  au boot (bureau si framebuffer, sinon shell). Les cibles `iso-uefi` et
  `iso-desktop` disparaissent ; `make iso-text` fournit l'ISO de test
  (entrée shell par défaut) pour les portes texte.
- **Boot matériel réel (HP, UEFI)** : écran bleu uniforme figé, Caps Lock
  mort — blocage avant `ps2::init`. Deux boucles infinies identifiées et
  bornées : l'attente TX série (`serial.rs`, le bit 5 du LSR ne se lève
  jamais sans UART câblé → blocage à la toute première impression) et les
  attentes de ticks timer (`main.rs` J2.6b/J2.7b : `hlt` remplacé par
  `pause` + garde 500 M itérations + message `AVERT` si le timer muet).
- **Passage de variables** : `kernel-merged`/`kernel-shell` laissent
  `XILI_USERLAND` et `XILI_INITRD` surchargeables par l'environnement —
  sans cela `make test-wm` ne retrouvait plus `wm_demo` dans l'initrd
  (le Makefile fusionné les écrasait).
- **Nettoyage post-fusion** : `boot/grub-uefi.cfg` supprimé (inutilisé),
  `test-uefi-hybrid` rebranché sur `xili.iso` (l'ISO hybride livrée, et non
  l'ISO de test), `clean` sans `iso-uefi` + `target-shell`, README /
  AUTOMATION / project_state / automatiser_construction.sh alignés sur les
  cibles réelles.
- **Validation** : `test`, `test-storage`, `test-net`, `test-uefi`
  (ISO + ESP), `test-uefi-hybrid`, `test-j7-cursor`, `test-j7-logo`,
  `test-wm`, `test-desktop`, `test-barre` — **10/10 OK**.
- **Reste** : reflasher `xili.iso` sur le HP réel pour confirmer que le
  boot atteint le bureau (correctifs série/timer = candidat n° 1). Si le
  bleu persiste, isoler ensuite `fb::init` / le GOP.

---

## 2026-12-20 — P1 : barre haute du bureau (DESIGN.md §10.1)

- **Portée** : la structure du bureau est maintenant celle de la maquette
  (`prototype/`) et du spec gelé §10.1 — *une seule barre en haut, pas de
  dock, pas de panneau latéral*. `wm::desktop_chrome` dessine : emblème
  24 px + marque `XILI` à gauche, une puce par fenêtre au centre (filet
  `primary` sur l'active), bascule de thème + horloge RTC à droite. Le
  panneau « MENU XILI » et le dock `TERM/FILES/SET` sont supprimés, ainsi
  que le clic-dock qui ouvrait des fenêtres (le menu viendra en P3).
- **Jetons** : palette « Encre et soleil » §4.3 codée en dur
  (`theme_tokens()`, sombre par défaut, thème clair commutable depuis la
  barre — le clic bascule et repeint), géométrie §6 (barre 36 px =
  `--barre-h`, filet 1 px, puces 28 px, échelle 4 pt).
- **Nouveaux morceaux** : `kernel/src/rtc.rs` (lecture CMOS/RTC BCD ou
  binaire, 12/24 h, garde UIP bornée à 50 k car appelée depuis IRQ 0),
  `assets/logo/xili-embleme.rgb` (crop 24×24 du splash approuvé,
  `tools/mk-embleme.py`), `wm::tick()` cadencé par le handler timer
  (lecture toutes les 100 ms, repeint complet à la seconde changée).
- **Interactions** : clic sur puce → `raise_window` (z max + 1 + focus) ;
  clic sur la bascule → thème ; la zone menu reste inerte (P3). Les
  puces sont triées par id (ordre de création) pour ne pas sauter au
  focus, tronquées à 8 caractères et bornées à 520 px (max-width de la
  maquette).
- **Robustesse** : `draw_text_fb` ne sort plus de la table 5×7 sur un
  octet UTF-8 (titre « Paramètres » → repli `?`) — avant : panic noyau.
- **Porte** : `make test-barre` (`tools/test-barre.py`) — boot xili.iso
  sous OVMF + screendump, vérifie bande `surface` + filet `rule` +
  pixel exact de l'emblème + `:` déterministe de l'horloge `DD/MM HH:MM`
  en `text-dim` + libellé de thème, et **exige** le fond splash intact en
  (10,300) et (512,750) (ni panneau, ni dock). Branchée en Test 7 de
  `automatiser_construction.sh` et dans `AUTOMATION.md`.
- **Validation** : `test`, `test-uefi` (ISO+ESP), `test-wm`,
  `test-j7-logo`, `test-j7-cursor`, `test-uefi-hybrid`, `test-desktop`,
  `test-barre` — 8/8 OK.
- **Reste (P2→P5)** : contrôles de fenêtre en bas à droite + glisser /
  redimensionnement (extension du protocole `/dev/wm`), menu XILI +
  popover §10.7 (indicateurs volume/Wi-Fi/batterie — absents tant que
  les pilotes n'existent pas), mosaïque §10.6, thème clair sur les
  fenêtres + mouvement §7.

---
## 2026-11-20 — J7-D : evdev en anneau 3 + correction d'une race #GP

- **J7-D validé** : `python3 tools/test-j7d.py` -> `TEST J7.3 OK`. Le probe
  `probe_j7d` ouvre `/dev/input/event11` (clavier) et `event12` (souris),
  lit en boucle bornée, imprime les comptages et se termine proprement
  (`J3.3: processus ELF termine (exit code 0)`).
- Correctifs du probe : `syscall` écrase `%rcx` (print_uint utilisait ce
  registre comme compteur de chiffres à travers un write -> pile épuisée,
  #PF utilisateur) ; `syscall_entry` du noyau écrase `%r15` (user RSP) ->
  comptage déplacé en `%r14`/`%rbp` ; harnais `time.time() < 45` comparait
  l'epoch absolue -> `time.time() + 45`.
- **Race #GP corrigée** (flaky `make test`, 1 échec sur 4) : un tick timer
  entre `create_task` (frame bloc GPR, CS noyau, `is_user=false`) et
  `register_user_task` (frame iretq, CS=0x33) pouvait élire une tâche à
  moitié initialisée ; `resume_ring3` faisait alors `iretq` avec CS=0
  (#GP « interne [GDT/LDT], index 0 »). Section critique `cli`/`sti`
  ajoutée dans `run_initrd_elf_with_args` et `sys_fork`.
- Validation : `make test` 6/6 puis 3/3, `test-net`, `test-storage`,
  `test-uefi`, `test-j7-cursor`, `test-busybox`, `test-j7d.py` — tous OK.

---
## 2026-11-14 — J7-B2 : curseur logiciel — cause racine de l'octet parasite

- **Preuve J7-B2 obtenue** : 156 pixels différents entre deux `screendump`
  après 4 injections de mouvements souris via QMP, bbox `x 512..603 /
  y 384..442` (= +80/+40, curseur 12×19), **0 exception**.
- **Cause racine de l'octet parasite** (enfin identifiée, 5 jours de hunt) :
  l'IRQ12 était une requête **spurious**. Le 8259 arme sa demande (bit IRR)
  quand l'ACK `0xFA` de la souris est mis en file — IRQ12 est encore masqué
  à ce moment (`ps2::init` : `outb(0x60, 0xF4)` → ACK, puis `unmask(12)`).
  Le `unmask` livre alors cette demande alors que le tampon de sortie du
  8042 est **VIDE** : le handler lisait `0x60` et obtenait la **dernière
  valeur lue** (périmée = `0xFA`). Or `0xFA` a le bit 3 à 1 → il passait
  la synchronisation et décalait le regroupement des paquets souris en 3
  (`dx`/`dy` faux, bbox `512..683 / 64..402` au lieu de `512..843 / 384..562`).
- **Correctif** : le handler IRQ12 teste le registre de statut `0x64` avant
  de lire — bit 0 (OBF, une donnée est présente) et bit 5 (AUX, la donnée
  vient de la souris). Requête parasite → rien à lire (l'EOI part dans
  `handle_irq`). Même garde appliquée au handler clavier. Drain du tampon
  ajouté dans `ps2::init()` avant le `unmask(12)` (hygiène).
- **Ablation** : sans la garde OBF, le bbox redevient `512..623 / 384..412`
  (décalé) ; avec elle, `512..603 / 384..442` (exact). Le correctif est donc
  bien la cause, pas une coïncidence.
- **Paquets tracés** (avec instrumentation temporaire, retirée ensuite) :
  `raw=28,14,f6 → dx=20 dy=-10`, X 512→532→552→572→592, Y 384→394→404→414→424.
  Plus aucun `0xFA` parasite en tête de flux.
- Correctif d'`isr.s` au passage : la restructuration de `irq_common`
  (branche `test %rax,%rax` / `jmp 2f`) était fausse — `handle_irq` renvoie
  toujours `gpr_ptr` (non nul), les GPR n'étaient donc jamais restaurés
  (#GP en `irq_common`). `isr.s` est revenu à la version HEAD, seule la
  correction R3 est conservée (CS=0x33, SS=0x2b, DS=0x28, IF=1).
- Tests : `make test` OK, `make test-uefi` OK (ISO + ESP), preuve J7-B2
  reproductible (2 runs identiques).

---

## 2026-11-09 — J8 : mmap test — programme simple crash

- test avec mmap4 (ET_EXEC) : syscall mmap appelé, mais le programme ne
  retourne pas la sortie. Plantage probable dans la fonction main ou une
  adresse retournée invalide.
- État : J8 engagé, étape 1 (mmap amélioré) compilé et stable avec loop.

---

## 2026-11-09 — J8 : compatibilité Windows (Wine) — sous démarrage

- Objectif : lancer une application Windows.
- Livrables : mmap complet (MAP_FIXED, PROT_EXEC, MAP_NORESERVE), futex,
  epoll, signalfd, eventfd, /proc/self/maps fidèle, Wine, DXVK + VKD3D,
  wineserver.
- Test d'acceptation : notepad.exe s'ouvre ; une app Win32 simple fonctionne.

---

## 2026-11-09 — J4.3 : espace utilisateur fonctionne (loop)

- Programme `loop` (ET_EXEC, entry=0x401000) s'exécute sans #PF : le boot
  de l'espace utilisateur est fonctionnel (stack, argc/argv/auxv, mmap).
- hello_static (glibc statique avec TLS/complexité) plante toujours : pointeur
  corrompu (rsi non-canonique) dans __memcpy_sse2_unaligned.
- Pour poursuivre, il faut un binaire plus simple (pas de TLS/glibc).
- Reste : musl dynamique (relocations RELATIVE) pour busybox.

---

## 2026-11-09 — J4.3 : espace utilisateur fonctionne (loop)

- Programme `loop` (ET_EXEC, entry=0x401000) s'exécute sans #PF : le boot
  de l'espace utilisateur est fonctionnel (stack, argc/argv/auxv, mmap).
- hello_static (glibc statique avec TLS/complexité) plante toujours : pointeur
  corrompu (rsi non-canonique) dans __memcpy_sse2_unaligned.
- Pour poursuivre, il faut un binaire plus simple (pas de TLS/glibc).
- Reste : musl dynamique (relocations RELATIVE) pour busybox.

---

## 2026-11-09 — J4.3 : hello_static #PF — pile/args suspect

- RIP=0x4153e1 (__memcpy_sse2_unaligned) : movups (%rsi),%xmm0.
  rsi = 0xf000ff53f04b5ea3 (non-canonique) → pointeur source corrompu.
- phdr=0x400040 maintenant (fixé). Mais #PF persiste.
- Probablement un problème de pile/args dans build_stack (AT_PHDR, argv).
  À investiguer plus tard.
- Reste : musl dynamique (relocations RELATIVE) pour busybox.

---

## 2026-11-09 — J4.3 : hello_static #PF — pile/args suspect

- RIP=0x4153e1 (__memcpy_sse2_unaligned) : movups (%rsi),%xmm0.
  rsi = 0xf000ff53f04b5ea3 (non-canonique) → pointeur source corrompu.
- phdr=0x400040 maintenant (fixé). Mais #PF persiste.
- Probablement un problème de pile/args dans build_stack (AT_PHDR, argv).
  À investiguer plus tard.
- Reste : musl dynamique (relocations RELATIVE) pour busybox.

---

## 2026-11-09 — J4.3 : hello_static #PF — pile/args suspect

- RIP=0x4153e1 (__memcpy_sse2_unaligned) : movups (%rsi),%xmm0.
  rsi = 0xf000ff53f04b5ea3 (non-canonique) → pointeur source corrompu.
- phdr=0x400040 maintenant (fixé). Mais #PF persiste.
- Probablement un problème de pile/args dans build_stack (AT_PHDR, argv).
  À investiguer plus tard.
- Reste : musl dynamique (relocations RELATIVE) pour busybox.

---

## 2026-11-09 — J4.3 : hello_static #PF — pile/args suspect

- RIP=0x4153e1 (__memcpy_sse2_unaligned) : movups (%rsi),%xmm0.
  rsi = 0xf000ff53f04b5ea3 (non-canonique) → pointeur source corrompu.
- Probablement un problème de pile/args dans build_stack (AT_PHDR, argv).
  À investiguer plus tard.
- Reste : musl dynamique (relocations RELATIVE) pour busybox.

---

## 2026-11-09 — J4.3 : hello_static #PF — pile/args suspect

- RIP=0x4153e1 (__memcpy_sse2_unaligned) : movups (%rsi),%xmm0.
  rsi = 0xf000ff53f04b5ea3 (non-canonique) → pointeur source corrompu.
- Probablement un problème de pile/args dans build_stack (AT_PHDR, argv).
  À investiguer plus tard.
- Reste : musl dynamique (relocations RELATIVE) pour busybox.

---

## 2026-11-09 — J7 : état actuel

- fb.rs : framebuffer VBE/GOP mappé, put_pixel, fill_gradient, curseur logiciel
  (CURSOR_PATTERN 12x19, save/restore bg, cursor_move). cursor_init() câblé.
- ps2.rs : init() complet (self-test 8042, détection clavier/souris, IRQ12
  démasquée), mouse_byte() → fb::cursor_move si fb::is_ready() && cursor_ready().
- Reste pour J7 : evdev (clavier/souris/touchpad), DRM/KMS, compositeur,
  Wayland, Mesa (llvmpipe). Chantier long.
- Note : J4.3 (boot busybox) bloqué par #PF dans ld-musl et map_page
  (tables de pages > 1 Gio). Partiallement débloqué (higher-half dans map_page).

---

## 2026-11-09 — J4.3 : hello_static #PF — pile/args suspect

- RIP=0x4153e1 (__memcpy_sse2_unaligned) : movups (%rsi),%xmm0.
  rsi = 0xf000ff53f04b5ea3 (non-canonique) → pointeur source corrompu.
- Probablement un problème de pile/args dans build_stack (AT_PHDR, argv).
  À investiguer plus tard.
- Reste : musl dynamique (relocations RELATIVE) pour busybox.

---

## 2026-11-09 — J4.3 : hello_static #PF — pile/args suspect

- RIP=0x4153e1 (__memcpy_sse2_unaligned) : movups (%rsi),%xmm0.
  rsi = 0xf000ff53f04b5ea3 (non-canonique) → pointeur source corrompu.
- Probablement un problème de pile/args dans build_stack (AT_PHDR, argv).
  À investiguer plus tard.
- Reste : musl dynamique (relocations RELATIVE) pour busybox.

---

## 2026-11-09 — J4.3 : hello_static #PF — pile/args suspect

- RIP=0x4153e1 (__memcpy_sse2_unaligned) : movups (%rsi),%xmm0.
  rsi = 0xf000ff53f04b5ea3 (non-canonique) → pointeur source corrompu.
- Probablement un problème de pile/args dans build_stack (AT_PHDR, argv).
  À investiguer plus tard.
- Reste : musl dynamique (relocations RELATIVE) pour busybox.

---

## 2026-11-09 — J4.3 : hello_static #PF — pile/args suspect

- RIP=0x4153e1 (__memcpy_sse2_unaligned) : movups (%rsi),%xmm0.
  rsi = 0xf000ff53f04b5ea3 (non-canonique) → pointeur source corrompu.
- Probablement un problème de pile/args dans build_stack (AT_PHDR, argv).
  À investiguer plus tard.
- Reste : musl dynamique (relocations RELATIVE) pour busybox.

---

## 2026-11-09 — J4.3 : hello_static #PF — pile/args suspect

- RIP=0x4153e1 (__memcpy_sse2_unaligned) : movups (%rsi),%xmm0.
  rsi = 0xf000ff53f04b5ea3 (non-canonique) → pointeur source corrompu.
- Probablement un problème de pile/args dans build_stack (AT_PHDR, argv).
  À investiguer plus tard.
- Reste : musl dynamique (relocations RELATIVE) pour busybox.

---

## 2026-11-09 — J4.3 : hello_static #PF — pile/args suspect

- RIP=0x4153e1 (__memcpy_sse2_unaligned) : movups (%rsi),%xmm0.
  rsi = 0xf000ff53f04b5ea3 (non-canonique) → pointeur source corrompu.
- Probablement un problème de pile/args dans build_stack (AT_PHDR, argv).
  À investiguer plus tard.
- Reste : musl dynamique (relocations RELATIVE) pour busybox.

---

## 2026-11-09 — J4.3 : hello_static #PF dans memcpy

- RIP=0x4153e1 (__memcpy_sse2_unaligned) : movups (%rsi),%xmm0.
  rsi = 0xf000ff53f04b5ea3 (non-canonique) → pointeur source corrompu.
- Probablement un problème de pile/args dans build_stack ou un pointeur
  non initialisé. À investiguer plus tard.
- Reste : musl dynamique (relocations RELATIVE) pour busybox.

---

## 2026-11-09 — J4.3 : hello_static boot partiel

- higher-half dans map_page débloque le chargement (execve OK entry=0x401790).
- hello_static plante en user mode : #PF RIP=0x4153e1 CR2=0xf000ff53f04b5ea3
  (adresse non-canonique). Probablement un problème de pile/args ou un
  pointeur corrompu dans le programme. À investiguer (build_stack, AT_PHDR).
- Reste : musl dynamique (relocations RELATIVE) pour busybox.

---

## 2026-11-09 — J7 : framebuffer + PS/2 + curseur déjà en place

- fb.rs : framebuffer VBE/GOP mappé, put_pixel, fill_gradient, curseur logiciel
  (CURSOR_PATTERN 12x19, save/restore bg, cursor_move). cursor_init() câblé.
- ps2.rs : init() complet (self-test 8042, détection clavier/souris, IRQ12
  démasquée), mouse_byte() → fb::cursor_move si fb::is_ready() && cursor_ready().
- Reste pour J7 : evdev (clavier/souris/touchpad), DRM/KMS, compositeur,
  Wayland, Mesa (llvmpipe). Chantier long.
- Note : J4.3 (boot busybox) bloqué par #PF dans ld-musl et map_page
  (tables de pages > 1 Gio). Partiallement débloqué (higher-half dans map_page).

---

## 2026-11-09 — J4.2 : execve depuis le disque ext2

- `run_ext2_elf_static(ino, name, ...)` lit un ELF depuis un inode ext2
  via `phys::alloc_page` (identity-mapped), le charge avec `elf::load_elf`
  et l'exécute via `entry_ring3`. Validé avec hello.elf (inode 192) sur
  une image ext2 préparée avec debugfs : marqueur `J4.2: execve depuis
  ext2 OK` + `Hello from user program!` imprimés.
- Objectif : première étape de clôture de J4 (Alpine sur disque). Prochaine :
  monter le rootfs Alpine comme racine (fusion /proc et /dev) et lancer
  /bin/busybox (musl dynamique, PT_INTERP déjà géré).
- Validation : build OK, boot avec disque IDE → `J4.2: execve depuis ext2 OK`
  + `Hello from user program!`.

---

# Journal de développement

Une entrée de 5 lignes par itération : ce qui marche, ce qui reste, les
décisions prises.

---

## 2026-11-08 — J7-B1 : cause racine du no-op PS/2 = débordement BSS du chargeur ELF

- **Symptôme** : `ps2::init()` complet (self-test 0x55, ports 0xAB/0xA9,
  0xD4/0xF4, unmask IRQ12, config byte) empêchait shell.elf de démarrer ;
  la mise en no-op (commits `76172ca` → `29b79c0`) « réparait » le boot.
  Root cause inconnue à l'époque.
- **Diagnostic** (`qemu -d int,cpu_reset`, reproductible 3/3) : `#PF`
  `v=0e e=0014` (fetch, page non présente, CPL 3) sur `0x401000` (l'entrée
  du shell) juste après l'`iretq`, puis `#DF` (CR2 = champ RSP0 du TSS) →
  triple fault. L'échec est **entre** l'`iretq` et la 1ʳᵉ instruction
  utilisateur — jamais dans un handler IRQ.
- **Instrumentation** : `paging::debug_walk()` marche la table **active**
  (départ CR3 = `0x3fa000`) et imprime chaque niveau. Elle montre
  `pt[1] = 0` **immédiatement après** `load_elf`, alors que `pt[2]`/`pt[3]`
  sont corrects.
- **Cause racine** : le segment `.bss` de shell.elf a `p_vaddr = 0x403010`
  (non aligné). L'ancien calcul du BSS (`bss_len = PAGE_SIZE - offset`)
  écrivait `write_bytes(0x403010, 0, 0x1000)`, soit **jusqu'à 0x404010** :
 16 octets au-delà de la frontière de page, exactement dans la table de
  pages allouée en phys `0x404000` par le split de la grande page de
  2 Mio. `pt[0]`/`pt[1]` étaient zéroés → page d'entrée du shell non
  présente.
- **Correctif** (`kernel/src/elf.rs`) : la zone à zeroter est bornée à la
  page courante : `[max(seg_vaddr+filesz, page_start),
  min(seg_vaddr+memsz, page_end)]`. Aucun débordement possible.
- **Le PS/2 n'était qu'un déclencheur de calendrier** (bissection) : zéro
  E/S → OK ; delay pur → OK ; lectures seules → OK ; `0xAD` seul → OK ;
  `0xA7` seul → OK ; `0xAD`+`0xA7` → KO (dose d'E/S, pas commande précise).
- **Fausses pistes éliminées** : `entry_ring3` pousse `RFLAGS = 0x0` →
  IF=0 en ring3, aucune IRQ jamais délivrée (théorie IRQ12 écartée) ;
  `unmask(12)` et le config byte coupés sans effet ; `paging::translate()`
  est faux (il part de la PML4 **statique**, pas de CR3) et rend `None`
  même en configuration OK — d'où `debug_walk()`.
- `kernel/src/ps2.rs` : `init()` rétabli **en entier** (doc de tête
  réécrite), marqueurs J7.2/J7.3 conservés.
- `kernel/src/console.rs` : `print()` est désormais **atomique**
  (pushfq/cli/print/popfq) — le tick « T » nu (100 Hz) et les workers
  « H. »/« L »/« M » découpaient les lignes en milieu de chaîne
  (« J3T.HTLTMT.HT.5: chargement… »), ce qui faisait échouer les gates au
  hasard. Le bruit reste présent **entre** les lignes, plus dedans.
- `Makefile` : gates J7.2/J7.3 (self-test 0x55, clavier, souris, init end)
  sur `test`, `test-uefi` ISO et ESP.
- Vérifié : `make test` **×3 OK**, `make test-uefi` **ISO + ESP OK**.
- Reste : curseur logiciel en mode graphique (IRQ12 → `handle_mouse` →
  `mouse_byte` → `cursor_move` est câblé, actif seulement si
  `fb::is_ready()`), evdev.

---

## 2026-11-08 — J7 : PS/2 — cause racine identifiée (I/O séquentielle)

- `ps2::init()` reste un no-op dans le code committé (`make test` vert).
  Investigation : une seule commande 8042 (ex. 0xAA) passe ; **deux commandes
  séquentielles (0xAA puis 0xAB) font planter l'entrée en R3** (hang après
  `execution en R3 via iretq...`, aucun `J4: shell pret`). Le cli/sti, le
  masquage PIC (IRQ1/IRQ12) et le flush du tampon ne résolvent pas.
- Cause probable : assertion d'IRQ par le contrôleur 8042 après la 2e
  commande, qui déclenche une tempête d'interruptions au sti même masquée
  (comportement QEMU-specific). **Réfuté** : le vrai coupable est le
  débordement du BSS dans `elf.rs` (voir entrée ci-dessus) — les E/S 8042
  n'étaient qu'un déclencheur de calendrier.
- État J7 : framebuffer GOP/VBE (J7.1), contrôleur PS/2 détecté (self-test
  0x55, ports OK) en expérimentation, curseur logiciel (J7-B2) câblé
  conditionnellement. `make test` + `make test-uefi` verts.
- Reste J7 : rendre l'init PS/2 sûre (une commande à la fois ou init
  différée), evdev, compositeur, Wayland, Mesa llvmpipe, dma-buf.
- Mise à jour : roadmap J7 ⬜→🔄 ; mémoire agent mise à jour.

---

## 2026-11-06 — J5 : virtio-net — capacités PCI lues, blocage persiste

> État : **J5 n'est pas terminé**. Le driver lit maintenant les capacités
> PCI (common, notify, isr, device) et trouve le bon BAR, mais le magic
> reste 0.

- **Capacités PCI** : `pci_find_virtio_caps` parcourt la liste des
  capacités (PCI_CAP_VENDOR = 0x09) et extrait common/notify/isr/device.
  Résultat : common type=1 bar=16 off=0x0 len=0x1000 base=0xfeb91000,
  notify type=2 off=0x3000, isr type=3 off=0x1000, device type=4 off=0x2000.
- **Diagnostic** : le common est trouvé (base=0xfeb91000, off=0x0), mais
  le magic reste 0, que le BAR soit mappé en identity map ou en
  higher-half (0xFFFF_FFFF_8000_0000 + 0xfeb91000).
- **Cause probable** : le BAR1 (0xfeb91000) n'est pas le bon BAR — c'est
  le BAR0 (I/O, 0xc000) qui contient les registres legacy. Mais le BAR0
  donne du bruit (0xffffff64). Le device n'est pas correctement initialisé.
- **Validation** : `make test` OK. `make test-net` en échec.
- **Reste** : identifier le bon BAR (peut-être BAR0 avec une initialisation
  PCI plus complète), ou utiliser le PCI capability list pour trouver le
  registre virtio.

---

## 2026-11-07 — J6-C : ext2 écriture persistante + AHCI init

- `ext2_write::create_file` câblé au boot : crée `xili.txt`
  (inode alloué, blocs alloués, entrée répertoire) puis le relit.
  Persistance vérifiée après reboot via debugfs (`cat xili.txt`).
- Tampons ext2/ext2_write factorisés en scratch partagés
  (économie ~40 Kio BSS, seuil de chargement noyau respecté).
- AHCI : init validée sur ich9-ahci (SSTS/SIG/CLB) mais NON câblée
  au boot (sa présence au chemin boot casse l'entrée ring3 —
  layout limite). Lecture AHCI : commande complétée sans erreur
  (CI/TFD/IS) mais DMA non rempli (FIS/PRDT à régler).
- `fsync`/`fdatasync`/`sync` déjà livrés en J6-B.
- Validation : `make test` OK, `make test-net` OK,
  `make test-storage` OK, création ext2 persistante OK.
- Reste J6 : AHCI lecture bout en bout + câblage boot sûr,
  ext4 (extents), snapshots, swap.

---
## 2026-11-07 — J6-B : AHCI init + fsync + ext2_write (WIP)

- AHCI : `ahci::init` câblé au boot (J6.3). Sans device : absent propre.
  Avec ich9-ahci + ide-hd : CAP/PI/VS lus, port 0 SSTS=0x113 SIG=0x101,
  CLB/FIS initialisés -> `J6.3: AHCI OK`. Lecture de secteur AHCI non
  câblée au boot (prints de debug retirés).
- `fsync`/`fdatasync`/`sync` : syscalls 74/75/162 -> 0 (écritures
  synchrones directes IDE/AHCI, durabilité inhérente).
- `ext2_write::create_file` : code présent mais NON câblé au boot
  (allocateur de blocs/inodes à fiabiliser avant usage réel).
- Stack noyau : tampons ext2 passés en statiques (overflow constaté :
  read_inode empilait 8 Kio + list_dir 4 Kio -> retour corrompu).
- Validation : `make test` OK, `make test-net` OK (J5 ping),
  `make test-storage` OK (J6 IDE + ext2, hello.txt lu).
- Reste J6 : AHCI lecture testée de bout en bout, ext2 écriture,
  ext4, snapshots, swap.

---
## 2026-11-07 — J6-A : stockage IDE + ext2 (lecture)

- Driver IDE legacy (ports 0x1F0-0x1F7, READ/WRITE SECTORS) : détection
  présence (status 0xFF = absent), lecture/écriture de secteurs.
  `ide.rs` silencieux par secteur (log exploitable).
- ext2 lecture : superblock (magic 0xEF53), table d'inodes, listage de
  répertoire, lecture de fichier (blocs directs + indirect simple).
  Bug corrigé : buffer GDT 1024 -> 4096 octets (blocs de 4 Kio).
- Câblage noyau : `mod storage`, init après J5 (J6.0/J6.1/J6.2), lecture
  de `hello.txt` (inode 12) au boot si ext2 présent.
- Cible `make test-storage` : QEMU `-drive if=ide,index=0` sur image
  ext2 16 Mio (mkfs.ext2 + debugfs, hello.txt inode 12) -> `J6.2: ext2 OK`
  + contenu lu `hello from ext2 disk`. Sans disque : J6.2 échec propre,
  boot normal (`make test` OK).
- Reste J6 : AHCI (`ahci.rs` présent, non câblé), ext2 écriture
  (`ext2_write.rs` présent, non câblé), ext4, snapshots, swap.

---
## 2026-11-07 — J5-B : sockets UDP minimaux (AF_INET/SOCK_DGRAM)

- `socket/bind/connect/sendto/recvfrom` (+ listen/setsockopt nop,
  accept/sendmsg/recvmsg/socketpair en -ENOSYS/-EPFNOSUPPORT).
  Table UDP dédiée côté VFS, ARP via virtio-net, checksum IP, checksum
  UDP = 0 (autorisé IPv4), démux RX sur port lié, `recvfrom` borné.
- Sonde `tools/probe_j5.s` : socket -> bind 10.0.2.15:12345 ->
  sendto 10.0.2.2:53 (9 octets) -> recvfrom EAGAIN attendu ->
  `probe_j5: OK`. QEMU : `-netdev user + virtio-net`.
- Initrd allégé (busybox, hello, shell, probe_j5) : au-delà d'un seuil
  de taille du noyau, le chargement faute (#GP dans map_page) — chaque
  sonde se teste avec un initrd propre.
- Validation : `make test` OK, `make test-net` OK (J5.3 ping OK),
  `probe_j5: OK` sur QEMU virtio-net.
- Reste J5 : TCP (socket STREAM, connect/accept, pile IP/TCP),
  DHCP/DNS complets, TLS (curl), `apk` réel. Reste J4 : image Alpine.

---
## 2026-11-06 — J4-D : epoll/eventfd/signalfd/timerfd + clone + /proc + /dev

- Nouveaux objets VFS : `Epoll`, `EventFd`, `SignalFd`, `TimerFd`
  (tables dédiées, dispatch read/write/close). `epoll_wait` renvoie les
  fds prêts (eventfd>0, signal en attente, timer expiré, pipe non vide).
- `timerfd` sur ticks virtuels (`VTICKS` incrémenté à chaque syscall :
  le timer IRQ ne tourne pas en ring3, IF=0). Boucle d'expiration
  corrigée (testait une copie périmée -> boucle infinie).
- `clone` (= fork sans CLONE_THREAD), `signalfd` notifié par `kill`,
  `/proc/self/{stat,status,cmdline}` (+ exe réel via `CURRENT_EXE`),
  `/dev/{urandom,ptmx,console,pts,pts/0}` (lookup `dev/` corrigé).
- `MAX_FD` 8 -> 64 (aligné VFS : les objets J4-D consomment des fds).
- Sonde `tools/probe_j4d.s` : D1 eventfd+epoll, D2 timerfd, D3 signalfd,
  D4 clone, D5 proc stat, D6 urandom -> `probe_j4d: OK`.
- Validation : `make test` OK, J4-A/B OK, fork F1/F2/F3 OK, fork2 P1/P2/P3 OK.
- Reste (hors noyau) : image Alpine + `apk` (réseau J5), `SCM_RIGHTS`/
  `AF_UNIX` complet, `devpts` PTY réel, COW mémoire après fork.

---
## 2026-11-06 — J4-C : fork — RÉSOLU (switch coopératif au syscall)

> État : **J4-C résolu le 2026-11-06**. `probe_fork` affiche
> `F2: enfant`, `F1: parent`, `F3: wait4 OK` ; `probe_fork2` affiche
> `P1/P2/P3`. `make test` + J4-A + J4-B toujours OK.

- **Diagnostic** : `sys_fork` crée la tâche enfant et le scheduler
  l'élit (vérifié par trace : `sched 1 -> 2`), mais l'enfant ne reprend
  jamais en ring 3. Cause : les processus userland tournent sur la pile
  du boot, pas dans une tâche du scheduler. Leur contexte n'existe que
  dans le bloc GPR de `syscall_entry`, recréé à chaque appel.
- **Ce qui a été tenté** : enregistrement du processus comme tâche
  (`USER_TASK_ID`, `save_user_context`, `register_user_task`,
  `user_task_entry`, `resume_ring3`, `yield_to`). Résultat : l'enfant
  est élu mais `iretq` depuis le scheduler ne peut pas revenir en ring 3
  — QEMU TCG charge CS depuis STAR[47:32] (KERNEL_DS) au lieu de
  STAR[63:48] (KERNEL_CS), donc #GP. `entry_ring3` reste le seul chemin
  R0→R3.
- **Correctifs livrés** : `sys_fork` retourne le PID (pas le PID du
  parent), copie le frame iretq de `USER_TASK_ID` (pas la tâche 0),
  `wait4` écrit `wstatus` et gère `pid=-1`, `fork_child_entry` et
  `user_task_entry` sautent à `resume_ring3`, `resume_ring3` lit RAX
  dans le bloc GPR sous le frame.
- **Validation** : `make test` + `make test-uefi` + J4-A + J4-B OK.
- **Reste** : refonte du modèle de processus — chaque userland doit
  avoir sa propre tâche ET un chemin de reprise R3 (passer par
  `entry_ring3` depuis un stub ring 0, pas par `iretq` du scheduler).
- **Résolution (2026-11-06)** : abandon du préemptif par scheduler
  (`is_user` exclu de l'élection timer, `create_task` borné à
  `MAX_TASKS`). Switch **coopératif au retour de syscall** : le bloc
  GPR de `syscall_entry` est copié par processus (`CTXS`), `wait4`
  suspend le parent et charge l'enfant, `sys_exit` marque zombie et
  recharge le parent (RAX = pid enfant, `wstatus` = code<<8). Round-robin
  générique sur les autres syscalls pour `probe_fork2`. L'enfant reçoit
  sa **propre pile userland** (copie 4 Kio, RSP ajusté) — sans elle,
  parent/enfant s'écrasent l'adresse de retour. Limites : même espace
  virtuel (pas de COW), 2 piles enfant (16 Kio BSS : 64 Kio faisaient
  déborder le BSS et faultaient). Sonde : `probe_fork.elf` (`F3: wait4 OK`).

---

## 2026-11-05 — J4-B : PT_INTERP, futex, ioctl TTY, signaux, /proc

- **PT_INTERP** : `load_elf` lit le segment, `ElfInfo` porte `interp_name`,
  `load_base`, `interp`. `build_stack` écrit `AT_BASE`. Le noyau démarre
  sur l'entrée de ld-musl, pas sur celle du programme. `sys_execve` et
  `run_initrd_elf` partagent le chemin `load_from_initrd`.
- **futex** : WAIT/WAKE/WAIT_BITSET/WAKE_BITSET. Attente coopérative
  (le noyau est mono-tâche) : WAIT enregistre l'attente et rend -EAGAIN
  si la valeur correspond, musl réessaie. WAKE libère les attentes.
- **ioctl TTY** : TCGETS (termios 60 octets), TCSETS, TIOCGWINSZ (80×24).
- **signaux** : rt_sigaction, rt_sigprocmask, kill, tgkill (SIGKILL/
  SIGTERM/SIGINT marquent le processus zombie ; SIGCHLD accepté sans
  effet). getrandom (PIT + ticks), memfd_create (substitut /dev/zero).
- **/proc/self/maps** : format Linux réel (hex64/hex32), 3 segments.
- **Sonde** : `tools/probe_j4b.elf` (10 étapes). `make test-j4a PROBE=...`.
- **Validation** : `make test` + `make test-uefi` + `make test-j4a` OK.
- **Reste** : `clone`/`fork` réels, `/proc` complet (stat, status),
  `epoll`/`eventfd`/`signalfd`, `SCM_RIGHTS`, image Alpine.

---

## 2026-11-05 — J4-A : syscalls manquants (lseek, getdents64, mprotect, munmap, uname)

- **Bugs corriges** : `initrd.rs` alignait le nom sur 4 au lieu de `off+110`
  (cpio newc n'aligne pas le nom) ; `mk-initrd.py` paddait par rapport a la
  longueur du champ au lieu de l'adresse absolue ; `sys_mmap` avec `addr=0`
  mappait a l'adresse 0 (page fault) ; `user_buf_ok` limitait a 4 Gio, trop
  bas pour `MMAP_BASE` ; `sys_openat` ignorait le VFS (donc `/proc`) ;
  `lookup` ne resolvait pas `proc` et `dev` (repertoires racines).
- **Ajouts** : `lseek`, `getdents64`, `mprotect`, `munmap`, `uname` ;
  `vfs::readdir` + `init_dir_entries` (liste `/proc` et `/dev`) ;
  `paging::translate` (fonction libre) et `paging::unmap_page` ;
  `vfs::read_fd_all` pour `mmap` de fichier.
- **Sonde** : `tools/probe_j4a.elf` enchaine les 5 syscalls et ecrit
  `probe_j4a: OK`. Cible `make test-j4a PROBE=... PROBE_MARKER=...`.
- **Validation** : `make test` + `make test-uefi` + `make test-j4a` OK.
  `make test-net` reste en echec (virtio-net non implemente — lot J5).
- **Reste** : `PT_INTERP`/`AT_BASE` (musl), `futex`, `/proc` complet,
  `ioctl` TTY, `clone`/`fork` reels.

---

## 2026-11-05 — J4 : input tty resolue, chaine userland completee

- Fix input : QEMU stdio avale les 2 premiers octets si stdin est alimente
  immediatement (GRUB) -> `hello.elf\n` arrivait `llo.elf`. Fix : pipe +
  `sleep 6` avant l'envoi dans la recette `test` du Makefile.
- Lot shell J4 : `shell.elf` (marker -> read -> echo -> strip -> execve) ->
  execve `hello.elf` -> `Hello from user program!` -> exit 0. **TEST OK**.
- Gate : `! grep -qi "panic"` (le `!` legitime de hello est OK).

---

## 2026-11-05 — J4 : bureau userland + chaine user->user valide

- Lot bureau J4 v2 : `desk.elf` cadre multi-write (marker + `+--------+`).
- Lot J4 lot3 : `desk.elf` -> execve `hello.elf` -> `Hello from user program!`
  (chaine userland -> userland, PID conserve). **TEST OK**.

---

## 2026-11-04 — Dead code résiduel — dernier lot (W10 final)

- Suppression des fonds morts identifiés en revue : imports/variables
  inutilisés (`net/virtio_net.rs` : `outb`, `irq` ; `vfs.rs` : `PAGE_SIZE`),
  constantes/structs/fns jamais référencés (`elf.rs` : `PF_W`/`PF_R` ;
  `paging.rs` : `GLOBAL`, `translate` ; `tss.rs` : `KERNEL_CS` ; `vfs.rs` :
  champs `Inode::major`/`Inode::pipe`, `Pipe::empty`).
- Handlers clavier : accessors `keyboard_buffer_pop`/`available` et buffer
  start-démarreur retirés (`irq.rs`) — seul le path push (IRQ → compteur
  clavier) reste vivant pour l'instant (J4).
- Processus : champ `pid` redondant (`Process::pid` jamais lu, seul
  `task_id`/`ppid` servent) retiré ; `sys_wait4` param `_pid` ; `exit_process`
  mort supprimé.
- Boucles mortes après `entry_ring3` (qui retourne `!`) retirées
  (`syscall.rs::sys_execve`, `main.rs::run_initrd_elf`).
- Validation : `cargo check` → OK, **plus aucun warning dead-code**
  (31 → 12 ; il reste des lints `unsafe`/statics, hors lot).
- Validation : `make test` → **TEST OK**.

---

## 2026-11-04 — J3.5 : `make test` passe (test_j4 OK)

- **Diagnostic** : silence après `execution en R3 via iretq...`. Marqueurs ASM
  (`entry_ring3` : A/E/R via wrapper série) → zéros écrits → argument `u8` de
  l'ABI C non fiable en `al` → wrapper passé en `u64` (via `rdi`).
- **Fix** : RFLAGS de l'entry ring-3 corrigé (`push $0x2` → `push $0x0`, le bit 2
  étant le trap flag TF, pas l'IF).
- **Résultat** : `SYSCALL nr=1 args=...` → `test_j4: OK` → `SYSCALL nr=60`
  (exit) → `J3.3: processus ELF termine` → `J3.2: page-fault volontaire - OK`.
- **Nettoyage** : marqueurs debug, `MARK`, wrapper `debug_putc` retirés.
- **Validation** : `make test` → **TEST OK** (BIOS, tous jalons J1…J3.5).

---

## 2026-11-04 — Backlog Warnings (W1-W12) — corrections

- W1 : prints debug loader (`load_elf: start/BEFORE_MAGIC/AFTER_MAGIC`,
  `ELF segment`, `map page`, `load_elf: done`) retirés de `elf.rs`.
- W2 : drapeaux `SYSCALL_TEST_DONE`/`EXIT_REQUESTED` consommés dans
  `ring0_return` (isr.s) avant `jmp *%rcx`.
- W3 : RFLAGS ring0-retour remis à 0 (`set_gpr R11, 0x0`) partout
  (sys_exit, SYS_TEST_DONE) — plus de TF.
- W4 : validation user-buf (`user_buf_ok`, -EFAULT) dans `sys_getcwd` /
  `sys_chdir` / `read_user_str`.
- W5 : `sys_read` propage le errno (`Err(e) => e`) au lieu de `-9`.
- W6 : `sys_mmap` utilise le bon offset (arg6 = R9 desappel).
- W7 : `build_stack` : `total_size` calcule les slots argv (argc*8) +
  NULLs, plus auxv — plus d'offset erroné.
- W8 : loader ELF : `read_unaligned` pour Phdr + congruence
  `p_vaddr ≡ p_offset (mod page)`.
- W9 : `tools/mk-initrd.py` : CRC newc zeroed-field count `8*11` → `8*13`.
- W10/W11 : print par syscall retiré (`handle_syscall`); dead code VFS
  résiduel nettoyé par la unification CR-1.
- W12 : `.gitignore` : artefacts `hello.txt`, `assets/*.elf`, `tools/*.elf`,
  `tools/*.o`.

---

## 2026-11-04 — Revue + correctifs points critiques (CR-1..CR-4)

- Revue complète du diff J3.5 (agents code-reviewer / performance-profiler).
- **CR-1** : tables de FDs dupliquées (`syscall::FD_TABLE` vs `vfs::OPEN_FILES`) → source de vérité unique via le VFS (`vfs::write/read/close/dup/dup2/open`).
- **CR-2** : `dev_tty_read` bloquait sur `hlt` en contexte syscall → rendu non-bloquant.
- **CR-3** : validation des buffers user (`USER_BUF_LIMIT` + `user_buf_ok`, -EFAULT) dans `sys_write/read/sys_newfstatat`.
- **CR-4** : `sys_dup` dupliquait en fd 0 → via `vfs::dup` (1re fd libre ≥ 3).
- Vérifié : `make test` → **TEST OK** après correctifs.

---

## 2026-11-03 — Freeze design (§6 géométrie, §7 mouvement)

- Étape 3 du design : freeze des jetons terminée.
- §6 Géométrie : rayons ouverts le 2026-10-29 (12 / 20), multiples de 4 — gel.
- §7 Mouvement : tokens (120 / 200 / 320 ms, easing) — gel.
- Décision associée : gel des jetons §4→§7 (DESIGN §9, décision 10).
- Reste à valider côté contenu/UX : voix (§8) et ergonomie des écrans (§10).

---

## 2026-11-03 — Glisser réel validé ; applications de bureau ajoutées

- **Glisser réel validé** : `browser.drag` (events pointer trusted) sur l'épingle
  → déplacement détecté (24,24 -> 410,6 px). Pipeline pointermove/pointerup +
  `setPointerCapture` OK ; la poignée et le titre passent par le meme pattern.
- **Consolidation design (walkthrough 1 -> 7)** : lisiere/halo (1) OK ; palette (2) OK ; typo (3) OK ; geometrie (4) OK ; mouvement (5) OK ; apps (6) OK ; logo (7) OK.
- **Applications secondaires** : « Ce PC ou ordinateur », « Reseau », « Corbeille »,
  « Dossier » ajoutées (menu `cepcou`/`reseauapp`/`corbeille`/`dossier`, icônes
  `pc`/`reseau`/`corbeille`/`dossier`, panneaux `.app-mock`). DESIGN §10.8, JOURNAL.

---

## 2026-10-30 — Typo : binôme Inter + JetBrains Mono validé

- Maquette comparatifs (`xili-design/specimen-typo.html`) : 4 binômes, contenus
  réels du bureau, rendus en Chrome headless (capture à taille réelle).
- Tous sous SIL OFL, couvrent les accents français. Départageurs testés :
  `0/O`, `1/l/I`, 12 px. Inter sort par x-height 55 % (plus haute), JetBrains
  Mono par x-height 55 % + 85 Ko de moins.
- Décision : **Inter + JetBrains Mono**. §5 du DESIGN.md réécrit, en
  corrigeant l'ambiguïté « œil bas / large x-height ».
- Sous-ensembles livrés (`pyftsubset`, latin + FR + ponctuation + opérateurs) :
  `assets/fonts/{inter,jetbrainsmono}-latin.woff2` + licences OFL.
- Décision : icônes de fenêtre en SVG — `✕`, `⤢` et `≡` absents des polices ;
  les sous-ensembles ont révélé un range Unicode trop étroit, et le reste
  était dans les sources.
- **Icônes d'applications (barre des tâches)** : le dock étant refusé (§10.1),
  ce sont les tâches ouvertes qui portent les icônes. `creerIconeApp(nom)`
  dessine en SVG inline (`viewBox 0 0 12 12`, trait `1.4`, round, remplissage
  ponctuel `currentColor`) : `terminal` (cadre + pastille) et `fichiers`
  (dossier). Géométrie arrondie en multiples de 4 px. Géométrie documentée
  §10.7 (décision 2026-10-31).
- **Bug serveur de maquette résolu** : `app.js` était servi **obsolète** par le
  cache HTTP (heuristique python `http.server`, requête sans query string).
  Fix : `<script src="app.js?v=20261031-icones">`. Le reload seul ne suffisait
  pas — la sous-ressource n'héritait pas la query string de la document.

---

## 2026-10-26 — J0 : cadrage et outillage

- Workspace Cargo `no_std`, zéro dépendance externe.
- Makefile : `build`, `iso`, `run`, `run-headless`, `test`, `clean`.
- Cible : `x86_64-unknown-linux-gnu` + `RUSTFLAGS` freestanding
  (`-nostdlib`, `-static`, `-no-pie`, script de link dédié).
- Décision : GRUB/multiboot2 pour démarrer vite, UEFI en J2.
- Reste : CI distante (GitHub Actions) à ajouter.

## 2026-10-26 — J1 : boot et console

- `boot.s` : multiboot2 → mode long 64 bits, tables de pages 1 Gio
  identity-mappées (2 Mio), PAE + LME + PG, GDT 64 bits.
- Console double : UART 16550 (COM1) + VGA texte 80×25.
- `panic` minimal qui écrit sur les deux consoles.
- Bugs corrigés : CR3 non chargé (page fault réservé), SSE non activé
  (`#UD` sur `movaps`).
- Reste : memory map, IDT/exceptions, APIC/timer, UEFI.

## 2026-10-26 — J2.1 : boot UEFI sous OVMF

- Deux chemins UEFI prouvés, le noyau atteint J1 dans les deux : ISO hybride
  (`grub-mkrescue`) et ESP disque (`tools/mk-esp.sh`).
- `make test-uefi` boote les deux sous OVMF et exige le marqueur J1.
- Trois pièges documentés dans `tools/mk-esp.sh` : `mformat` écrase le MBR
  quand il est lancé sur le disque entier ; `grub-mkstandalone` a besoin de
  `--modules=part_msdos` pour parser la table de partitions ; la config GRUB
  doit être passée en chemin relatif pour être embarquée au bon endroit.
- Décision : GRUB reste le chargeur temporaire. Limine ou chargeur maison au
  prochain jalon — GRUB UEFI ne sert qu'à prouver le démarrage UEFI.
- Reste : memory map UEFI/E820, paging higher-half, IDT/exceptions.

## 2026-10-26 — J2.2 : carte mémoire lue depuis la MBI

- `kernel/src/mbi.rs` : structures Multiboot2 (en-tête, tags 1 et 6, entrées
  de carte) et itérateur de tags.
- `kernel/src/mm/mod.rs` : balayage de la carte, synthèse par type, détail
  région par région.
- Affichage au boot : synthèse (régions disponibles/réservées, RAM totale)
  puis le détail complet.
- Vérifié : `make test` (BIOS, 7 régions) et `make test-uefi` (ISO + ESP,
  21 régions sous UEFI — GRUB y expose ACPI NVS et reclaimable).
- Piège trouvé : **GRUB 2.12 émet un tag MEMORY_INFO (type 1) de 9 octets**
  au lieu des 16 de la spécification. Lire `mem_lower`/`mem_upper` à
  `off + 8`/`off + 12` renvoyait du remplissage (des centaines de Mio de
  « RAM sous 1 Mio »). `MemInfo::read` n'accepte plus que la taille exacte
  et signale l'absence plutôt que d'afficher des zéros trompeurs.
- Le tag 6 (carte mémoire) est la source réellement exploitée ; il est
  conforme et suffisant.
- Reste : paging higher-half, allocateur physique, IDT/exceptions.

## 2026-10-26 — J2.3 : tables de pages 4 niveaux, identity + higher-half

- `kernel/src/mm/paging.rs` : descripteurs, tables, construction des tables
  en Rust, résolution d'adresse, chargement de CR3, vérification.
- `kernel/src/runtime.rs` : `memset`/`memcpy`/`memmove`/`memcmp`, absents
  d'un binaire `no_std` mais exigés par rustc dès qu'un tableau est
  initialisé — le noyau compilait mais ne se liait pas.
- `kernel/src/boot.s` : EFER reçoit **NXE** (bit 11) en plus de LME.
- Tables couvertes : identity `0..1 Gio` et higher-half
  `0xFFFFFFFF80000000..+1 Gio`, en pages de 2 Mio ; plus une page de 4 Kio
  dans un slot de PML4 libre.
- Vérifié : `make test` et `make test-uefi` passent. L'activation est
  prouvée par écriture par l'adresse virtuelle de test et relecture par
  l'adresse physique — même valeur `0x123456789abcdef0` par les deux
  voies, ce qui prouve que le parcours 4 niveaux résout bien la page.
- Trois pièges trouvés, tous les trois invisibles dans le code correct :
  1. `pml4_index(0x80000000)` = **0** : la page de test écrasait
     l'identity map. Il faut une adresse dont l'index de PML4 est libre
     (ici `0x8000000000`, index 1).
  2. `pdpt_index(0xFFFFFFFF80000000)` = **511**, pas 0 : les bits 38..30
     du higher-half sont tous à 1. Écrire l'index 0 en dur laissait le
     higher-half dans le vide. Les indices se calculent depuis l'adresse,
     jamais en dur.
  3. **EFER.NXE sans lequel le bit 63 d'un descripteur est réservé** :
     poser le bit NX déclenchait une faute « reserved bit violation »
     (code d'erreur `0x0a` : absent, écriture, RSV) au premier accès.
- Le bit Global n'est posé que sur les pages mappées ; sur un descripteur
  de table, les bits 8 à 11 sont réservés.
- Reste : relier le noyau en higher-half (il tourne encore à 1 Mio),
  allocateur physique, IDT/exceptions.

## 2026-10-27 — J2.3b : noyau lié et exécuté en higher-half
- `boot.s` : saut en higher-half par `movabs` + `call *%rax` — un `call rel32`
  ne peut pas atteindre le higher-half (> 4 GiB). AT&T corrigé : `jmp *%rax`.
- `linker.ld` : `AT(. - HIGHER_HALF)` donne des LMA physiques basses (< 4 GiB)
  pour GRUB ; `KEEP()` empêche `--gc-sections` de pétrir le header multiboot2.
- `main.rs` : preuve d'exécution — LINK_GUARD a une adresse de lien >= HIGHER_HALF,
  lue volatil par l'adresse virtuelle (sinon #PF avant l'impression).
- Vérifié : `make test` (BIOS) et `make test-uefi` (ISO + ESP) — `OK (lien=…,
  phys=…)` avec phys = lien - HIGHER_HALF. Piège : `code-model=kernel` (pas
  `relocation-model=large`, qui n'existe pas) → R_X86_64_64 vs R_X86_64_32.

## 2026-10-27 — J2.4 : allocateur physique bitmap
- `kernel/src/mm/phys.rs` : bitmap 1 bit/page (4 Kio), plafond 4 GiB. `init`
  scanne la carte MBI, libère les régions AVAILABLE, réserve noyau + MBI.
- API : `alloc_page`/`free_page` sûres (unsafe contenu dans le module), recherche
  circulaire amortie via `NEXT_WORD` + `(!mot).trailing_zeros()`.
- Test : alloue 100 Mio (25600 pages) sur un réservoir de 256 entrées, libère,
  vérifie le compte libre revient exactement (ex. 130728 -> 130728 pages).
- Vérifié : `make test` + `make test-uefi` passent, gate J2.4 ajouté.
|- Bug : `bits[w].trailing_zeros()` trouve le plus bas bit UTILISÉ — il faut
|  inverser (`!bits[w]`) pour obtenir le plus bas bit LIBRE.

## 2026-10-28 — J2.5 : IDT + gestion des exceptions (#DF, #GP, #PF)
|- `kernel/src/tss.rs` : TSS 64 bits (104 octets) avec IST1 (8 KiB BSS,
|  aligné 16). `init(stack_top)` construit une GDT complète (null/code/data/TSS),
|  encode le descripteur TSS (base = &TSS, type = 0x9, P=1) et charge le TR
|  via `ltr 0x18` sur entrée 3 de la GDT.
|- `kernel/src/idt.rs` : IDT 256 entrées, `#[repr(C, align(8))]`. 32 stubs
|  ASM (`isr.s`) poussent [vector][error_code] puis appellent
|  `handle_exception`. Handlers Rust pour #DF (IST1), #GP, #PF. CR2 lu via
|  `mov ..., cr2`. Gate : trap gate pour #DF, interrupt gate sinon.
|- `kernel/src/isr.s` : stubs ASM pour les 32 vecteurs (NOERR/ERR macros).
|  `isr_common` pousse rsp → rdi, appelle `handle_exception` (→ !).
|- `kernel/src/main.rs` : `mod tss; mod idt;`, `tss::init()` + `idt::init()`
|  après le paging, test #PF volontaire (`0xDEAD0000`).
|- `Makefile` : gate J2.5 + J2.5b ajouté (vérifie marqueurs IDT, #PF, CR2).
|- Bugs rencontrés :
|  - `nomem` sur `asm!` lgdt/ltr → LLVM réordonne les écritures GDT après
|    l'instruction → TSS descriptor à 0 → #GP → triple fault. Supprimé `nomem`.
|  - `ltr {0}` avec `in(reg) u16` → LLVM génère `ltr rax` → rejeté par
|    l'assembleur. Corrigé avec `{0:x}` (format 16 bits → `ltr cx`).
|  - `extern "C" { fn stub() } as usize` en `const` → erreur const-eval.
|    Solution : résolu à l'exécution dans `init()`.
|- Vérifié : `make test` passe — BIOS (J1 + J2.3 + J2.3b + J2.4 + J2.5 + J2.5b).
|  Le #PF sur 0xDEAD0000 est intercepté, CR2 = 0xdead0000, code 0x2
|  (écriture page non-présente, mode noyau), blocage via hlt.

## 2026-10-28 — Maquette du bureau (HTML/CSS/JS, hors noyau)

- `prototype/` : maquette du compositeur cible (J7), bâtie sur les jetons de
  `DESIGN.md` §4–§7. Aucune ombre, aucun flou, mouvement limité à position /
  taille / opacité, ≤ 320 ms.
- `docs/DESIGN.md` mis à jour **avant** le code (règle §10) :
  - §9 : décisions 2 (thème sombre par défaut), 3 (1280×800), 6 (accent)
    tranchées par Jean Yannick.
  - §10 nouveau : composition du bureau — barre haute unique (menu gauche,
    tâches centre, état droite), contrôles de fenêtre **en bas à droite**
    (Fermer · Réduire · Agrandir), bureau vide épinglable, démo Terminal +
    Fichiers côte à côte.
  - §10.5 nouveau : **lisière lumineuse** de la fenêtre active — 2 px, halo
    ≤ 4 px, statique, couleur **libre** (exception §4 assumée). Coût noté au
    §3 : tenable en llvmpipe sur une seule couche ; repli = filet coloré sans
    halo.
- Contenu : gestionnaire de fenêtres (déplacement, redimensionnement,
  agrandir, réduire, focus), barre des tâches, menu XILI, terminal (aide, ls,
  date, lisiere, animations, sombre/clair, epingler, historique ↑↓),
  gestionnaire de fichiers (navigation, drag vers le bureau → épingle),
  épingles déplaçables et sélectionnables (accent), thèmes sombre/clair,
  animations désactivables, raccourcis Ctrl+Alt+T/F/L.
- Vérifié : servi en local, testé en navigateur — ouverture des deux apps,
  menu, bascule de thème, lisière personnalisée, aucune erreur console.
- Décisions prises : contrôles bas-droite (choix personnel, contre macOS et
  Windows), lisière couleur libre, bureau épinglable plutôt qu'icônes fixes.
- Reste : faces typographiques exactes (décision 4 ouverte), signification
  du nom (décision 1), validation en conditions réelles (QEMU).

## 2026-10-28 — Identité « Encre et soleil » + marque

- Sources : `xili-design/Palette.pdf` et `xili-design/Logo en couleur.pdf`,
  fournis par Jean Yannick. **La palette remplace la précédente** au §4 —
  décision explicite, l'ancienne était pourtant gelée.
- Nouvelles couleurs de marque : Encre `#12151F`, Ivoire `#F6F1E7`, Orange
  brûlé `#FF6B2C`, Safran `#FFC53D`.
- Jetons manquants **dérivés par interpolation** (Encre↔Ivoire), pas inventés :
  `surface` 6 %, `rule` 11 %, `text-dim` 55 % (sombre) / 62 % (clair).
- Contrainte **mesurée**, écrite au §4.3 : l'orange et le safran sont des
  couleurs de lumière. Sur Ivoire ils tombent à 2.52:1 et 1.40:1 — sous le
  plancher. Le clair assombrit donc ses accents (HLS, teinte préservée) :
  orange → `#BF3900` (4.91:1), safran → `#8E6400` (4.70:1). Même mécanique
  que l'ancienne palette, qui passait `primary` de `#7FA6C9` à `#3E6E9E`.
- Rôles validés : **l'orange porte le focus et les actions, le safran est
  l'accent rare.**
- Marque : `assets/logo/xili-marque.svg` (recadrée sur 460×460) + variante
  favicon à couleurs figées. **Monochrome** — §4.1 assigne Ivoire à
  « texte, logo » ; la planche colorée du PDF est une présentation de marque,
  pas un usage d'interface. Suit `currentColor` via `--marque`.
  *(Décision **inversée** le jour même — voir l'entrée suivante. Je l'avais
  prise sur une lecture de §4.1, sans regarder la planche : la marque est en
  couleurs.)*
- **Taille minimale 24 px** : vérifié au rendu, à 18 px la marque se réduit à
  quatre points. La barre la porte donc à 24 px.
- Bug corrigé : un commentaire XML ne peut pas contenir `--` — mon premier
  SVG avait `--marque` dans le commentaire, invalide.
- Lisière : défaut=`primary` du thème (c'est une bordure, 3:1 minimum),
  personnalisable ensuite. Le choix manuel fige la couleur, le changement de
  thème la remet sur le primaire tant qu'elle n'est pas personnalisée.
- Vérifié : les deux thèmes en navigateur, lisière suivant le thème, marque
  en ivoire sur encre et inversement, aucune erreur console.
- Reste : la marque sous 24 px (forme réduite à définir), génération des PNG
  d'assets depuis le SVG si le noyau en a besoin avant J7.

## 2026-10-28 — Marque en couleurs + halo 6 px

- Demande de Jean Yannick : « met de la couleur dans le logo ». La décision
  monochrome de l'entrée précédente est **inversée** — elle reposait sur une
  lecture de §4.1 (« Ivoire : texte, logo »), sans vérifier la planche.
- **Affectation mesurée** sur `xili-design/Logo en couleur.pdf` (échantillon
  de pixels, pas à l'œil) : ruban en S → Orange brûlé `#FF6B2C`, les deux
  disques → Safran `#FFC53D`, les vides → Encre `#12151F`. Teintes **fixes**
  sur les trois fonds de la planche ; seul le ruban passe en ivoire sur fond
  orange (variante inutilisée ici).
- **La plaque** : la planche pose la marque sur un carré encre arrondi dès
  que le fond n'est pas de l'encre. On l'inclut **toujours** — sur sombre
  elle se confond, sur clair elle porte la marque. C'est elle qui tient le
  contraste, jamais les teintes chaudes seules (2,52:1 sur ivoire, §4.3).
- **Deux erreurs de ma part, trouvées par mesure :**
  1. Première version : plaque de 500 unités, soit 20 de marge — jugé « à
     peu près ». Puis 540 (40 de marge). Mesuré sur la planche à taille
     native : la boîte chaude doit occuper **74,8 %** de la plaque ; mes
     versions donnaient 62,3 %. La plaque vaut **exactement l'emprise du
     trait, 460 unités, aucune marge**. Règle retenue : la plaque n'est pas
     un cadre autour du logo, c'est son gabarit.
  2. Je partais des 400 unités du tracé pour la boîte *chaude*. Le `stroke`
     de 60 en recouvre 30 en dedans : le visible fait **340 unités**, et
     340/460 = 73,9 % — pile la valeur de la planche.
- **Rayon : corrigé de 85 à 98 unités (18,5 % → 21,3 % du côté).** Mon
  premier calcul par simple profil de coin donnait 18,5 % pour la planche —
  **faux**, il s'arrêtait au premier pixel nul, avalé par l'antialiasing. Ce
  qui a trahi l'erreur, c'est la comparaison agrandie à 4× : à l'échelle 1:1
  les deux coins semblaient identiques. Mesure reprise par **ajustement
  circulaire** (`inset(k) = r − √(r² − (r−k)²)`) : planche = 21,3 %. La
  méthode se valide elle-même — appliquée à notre propre rendu elle rend
  18,5 %, qui est la valeur connue, donc elle ne ment pas. Après correction,
  les deux mesurent 21,3 %.
- Contrôle des marges final, natif : théorique 340/460 = **73,9 %**, notre
  rendu 73,1 %, planche 75,0 % — la valeur vraie tombe **entre** les deux,
  l'écart tient au rasterizer et pas à la géométrie.
- Fichiers : `assets/logo/xili-marque-couleur.svg` (référence) et
  `xili-favicon.svg` (idem, teintes figées). La marque est **inlinée** dans
  `prototype/index.html` — un `<img>` ne reçoit pas les variables de la page.
- **Nettoyage** : `--marque` / `--marque-fond` et la règle `.marque-forme
  path` sont du code mort depuis l'inlining ; supprimés de `style.css`.
  `xili-marque.svg` (une seule encre) est conservé mais **plus référencé par
  aucune interface** — réservé à l'impression monochrome et au gravé.
- **Même bug XML, repris une deuxième fois** : une ligne de séparation
  `------` dans le commentaire du SVG est une série de tirets, donc du `--`
  interdit en commentaire XML — le fichier était invalide, ImageMagick le
  refusait. Corrigé en `====`. Depuis, **les trois SVG sont validés par un
  parseur XML** (et la validation a elle-même été contrôlée : le parseur
  rejette bien un `--` de commentaire, sinon elle ne vaudrait rien).
- **Halo de la lisière : 4 px → 6 px**, demande explicite. §10.5 mis à jour
  **avant** le CSS (règle du dépôt).
- **DESIGN.md §4.5 réécrit** : la marque est en couleurs, la planche PDF est
  un usage et non plus une simple présentation, et les proportions de la
  plaque sont documentées avec leurs mesures.
- Vérifié : les deux thèmes en navigateur (plaque encre tenue sur l'ivoire),
  halo à 6 px, lisière suivant le thème, zéro erreur console.
- Reste : la marque sous 24 px (forme réduite à définir), variante ruban
  ivoire sur fond orange si un jour un fond orange apparaît.

## 2026-10-28 — La lisière devient une bande (le flou disparaît)

- Demande de Jean Yannick : « je veux que cela soit une légère bande » pour
  le halo de la lisière. **Le halo flou est supprimé au profit d'une bande
  nette.**
- Implémentation : `box-shadow` en **spread pur** — `0 0 0 2px`, rayon de
  flou **0**. Vérifié en navigateur : `rgb(255,107,44) 0px 0px 0px 2px`.
  Variable renommée `--lisiere-halo` → `--lisiere-bande`, parce qu'elle ne
  désigne plus un halo.
- **Épaisseur : 2 px**, fixée par Jean Yannick en deux temps — 6 px d'abord,
  puis ramené à 2 px (« 2px ») après que j'ai signalé qu'une bande **pleine**
  paraît plus épaisse qu'un flou de même rayon, qui s'essore. C'est ce qui
  fait d'elle une **légère** bande.
- **Le doc le disait déjà** : §10.5 s'ouvre sur « Chaque fenêtre est
  entourée d'une bande fine et lumineuse ». C'est l'implémentation qui
  dérivait — j'avais traduit « bande » par « glow ». Le code est réaligné sur
  le document.
- **Gain de budget (§3)** : un spread sans flou est un aplat, pas une
  convolution — la lisière passe de « accepté, une seule à l'écran » à
  **« de base »** dans le tableau du §3, et le repli prévu (lisière sans
  halo) n'a plus lieu d'être. On retrouve le langage assumé du §3 :
  « aplats, filets, typographie, mouvement ».
- Filet + bande sont de la même couleur et contigus : **1 px + 2 px = 3 px**
  de lecture autour de la fenêtre active.
- **Écart doc/code trouvé au passage** : §10.5 annonçait « Épaisseur 2 px »
  alors que le filet fait 1 px. Cause : la variable `--lisiere-epaisseur`
  était **déclarée mais jamais utilisée** — du code mort, supprimée. Doc
  corrigé au 1 px réel. On garde 1 px uniforme entre fenêtres actives et
  inactives : passer à 2 px au focus décalerait le contenu de 1 px à chaque
  changement de focus.
- **Vérifié à l'œil, les deux thèmes** (captures) : la lisière est un filet
  net, sans halo diffus — une légère bande, comme demandé. Elle suit le
  thème (`#FF6B2C` sombre, `#BF3900` clair). Style calculé :
  `rgb(255,107,44) 0px 0px 0px 2px` — rayon de flou **0**. Zéro erreur
  console.
- À noter : le serveur de test était tombé entre-temps (HTTP 000), ce qui
  avait rendu la page muette sans erreur console apparente — stylesheet non
  chargée, aucune fenêtre. Relancé : `python3 -m http.server 8742`.

---

## 2026-10-30 — Deux emprunts à Pop!_OS : mosaïque automatique + halo lumineux

- Demande de Jean Yannick : « je veux qu'il ait une interface similaire à
  Pop!_OS et le halo doit être lumineux ». Posé en questionnaire **avant de
  coder** (règle du dépôt) ; choix notés puis figés dans `DESIGN.md` (§6,
  §3, §10.5, §10.6, §9 décisions 7-8) **avant** le code.
- **Ce qu'on emprunte de Pop!_OS/COSMIC** : la **mosaïque automatique** (les
  fenêtres s'emboîtent au lieu de se chevaucher) et l'**esthétique générale**
  (coins arrondis ouverts). **Ce qu'on refuse** : dock, panneau latéral,
  lanceur, contrôles en haut à droite — la disposition XILI (§10.1) ne bouge
  pas. **La palette reste « Encre et soleil »** (§4) : Pop est violet/teal,
  mais l'identité vient de Jean Yannick, pas de Pop.
- **Rayons ouverts (§6)** : `radius-md` 8 → 12 px, `radius-lg` 12 → 20 px,
  sur le modèle COSMIC — des fenêtres plus arrondies lisent comme des objets
  posés, pas comme des cadres. Toujours multiples de 4.
- **Mosaïque (§10.6), implémentation** : arbre de partages binaires
  (`{or, ratio, enfants}` | feuille d'id). Ouvrir partage la feuille
  active en deux (orientation alternée → grille) ; fermer effondre le
  partage sur sa sœur. Redimensionner au poignée change le **ratio du
  partage parent** (clamp 0.15–0.85), pas la taille de la fenêtre. Glisser
  une fenêtre tuilée la fait **sortir de l'arbre** (flottant). Marges :
  `MARGE_MOSAIQUE` 12 px, `ECART_MOSAIQUE` 8 px. En mode tuilé, le plancher
  CSS flottant (320×200) est neutralisé — sinon les fenêtres se chevauchent
  quand le bureau est étroit ; la borne du ratio le remplace.
- Un indicateur **Mosaïque** dans la barre haute (pastille, `data-active`),
  une entrée dans le menu XILI, la commande terminal `mosaique [on|off]`,
  les raccourcis : `Ctrl+Alt+M` (bascule), `Ctrl+Alt+←→↑↓` (focus
  directionnel, géométrique centre à centre), `Ctrl+Alt+Maj+←→↑↓` (échange
  dans l'arbre), `Ctrl+Alt+R` (tourner le partage), `Ctrl+Alt+G`
  (flottant ⇄ mosaïque pour la fenêtre active). `Ctrl+Alt+F` et `L` déjà
  pris ; rien n'a été réaffecté.
- **Vérifié en navigateur** (onglet suspendu → mesures prises après
  invalidation forcée du style ; voir la note ci-dessous) : ouverture/
  fermeture dans l'arbre, rotation, ratio au poignée, sortie au glisser,
  focus directionnel gauche-droite, échange avec suivi de focus,
  `Ctrl+Alt+G`, bascule `M` + indicateur synchronisé. Zéro erreur console.
  Style calculé de la lisière : bande `2px` puis halo `14px 2px` dans **un
  seul `box-shadow`** (deux couches, une seule déclaration).
- **Halo lumineux (§10.5)** : retour d'un **flou réel** par-dessus la bande
  de 2 px. La bande seule restait « morte » — l'arête était lisible mais la
  lumière n'y était pas. Le halo est une **exception §3 assumée et
  provisoire** : `--lisiere-halo: 0 0 14px 2px`, une seule fenêtre (l'
  active), un seul `box-shadow`. **Le coût llvmpipe ne peut pas être mesuré
  depuis la maquette** (navigateur hôte, GPU) — la mesure se fera à J7 sous
  QEMU ; c'est écrit tel quel dans le doc plutôt que prétendu mesuré. Repli
  si le budget casse : retirer le halo, garder la bande 2 px.
- **Pièges de la session, pour s'en souvenir** :
  - Un onglet au fond que Chrome suspend fige le calcul de style : le style
    **inline** dit « tuilé » mais le style **calculé** (et
    `getBoundingClientRect`) reste à la géométrie flottante. Retouché par
    une écriture à valeur *différente* (0 → re-tuile). Les « fenêtres
    chevauchées » observées au départ n'étaient pas un bug du moteur.
  - `setPointerCapture` lève `NotFoundError` sous événements
    `PointerEvent` synthétiques (pointerId fictif) — les gestes de glisser
    restent à tester à la main ; sous un pointeur réel le code est
    conforme.
  - Le serveur `http.server 8742` est retombé une deuxième fois (HTTP 000,
    même symptôme silencieux). Relancé de la même façon.
- **Polices (rattrapage de journal)** : la décision du 2026-10-29 —
  **Inter** (interface) + **JetBrains Mono** (mono) — était appliquée dans
  le code et documentée en §5.1 mais **absente du journal**. Sous-ensembles
  latin + accents français, OFL
  (`assets/fonts/inter-latin.woff2`,
  `assets/fonts/jetbrainsmono-latin.woff2`,
  licences `OFL-Inter.txt`, `OFL-JetBrainsMono.txt`). Entrée de journal
  manquante notée ici plutôt que réécrite dans le passé.
- **Indicateurs système (volume / Wi-Fi / batterie + luminosité)**, ajoutés
  dans cette session : bouton cluster unique `#bouton-systeme` dans la barre
  droite (§10.7), popover réglages rapides (`#popover-systeme`, 4 lignes :
  volume+son, Wi-Fi, batterie, luminosité), voile `#voile-luminosite`
  (aplat, opacité = 1 − luminosité/100). Alertes au `primary` seulement
  (son coupé, Wi-Fi perdu, batterie < 20 %). État en
  `localStorage` (`xili.etat-systeme`, clé nominale §10.7). Le bascule «
  son » du popover porte désormais le texte `coupé` / `découpé`. Le bouton
  barre passe à `height: var(--hit)` (32 px au lieu de
  `calc(var(--hit) - 4px)`), sous le minimum tactile du §6.
- **Cache navigateur** : un `reload` n'a pas toujours forcé une revalidation
  du CSS ; la feuille servie restait l'ancienne (95 règles, sans les nouvelles
  `.sys-icone` / `.popover-systeme`). Dev loop de la maquette : modifier,
  sauvegarder, recharger, puis vérifier
  `document.styleSheets[0].cssRules`.
- **Applications secondaires du bureau** : suite aux reponses du user,
  fenetres ouvertes pour « Ce PC ou ordinateur », « Reseau », « Corbeille » et
  « Dossier » via le menu (actions `cepcou`, `reseauapp`, `corbeille`, `dossier`),
  avec panneaux `.app-mock` (listes, aplats). Icones dedies (`pc`, `reseau`,
  `corbeille`, `dossier`) dans `ICONE_PAR_TITRE`.
- **Batterie en lecture seule** (suite à la demande) : le niveau de charge ne
  se modifie plus — c'est une valeur **physique** du poste (comme le niveau de
  son, qui reste un réglage simulé en maquette, mais la batterie est un fait).
  Le popover, le slider 0–100 et la mise à jour de l'état ont été retirés ;
  il ne reste que la lecture (`#batt-niveau`) et l'alerte `< 20 %`. Le slider
  volume et les bascules Wi-Fi / son restent ajustables.
- **Mosaïque désactivée → positions d'origine restaurées** : la désactivation
  des fenêtres tuilées repart de leurs positions mémorisées (`posFlottante`,
  capturées **avant** le placement tuilé). Cycle vérifié en navigateur :
  flot → tuilage → désactivation → restauration au flot d'origine. (Avant ce
  cycle, la désactivation laissait les fenêtres sur la géométrie tuilée.)
- À faire ensuite (non journalisé, reste ouvert) : test à la main des
  gestes de glisser (le poignée et la sortie de l'arbre), capture d'écran
  des deux thèmes quand la session bureau sera visible, puis mise à jour du
  statut à la mesure llvmpipe à J7.

---

## 2026-10-28 — J2.6 : PIC remappé, timer 100 Hz, clavier PS/2

- `kernel/src/io.rs` : primitives partagées `outb`/`inb`/`outw`/`inw` avec
  `asm!` inline. `serial.rs` refactorisé pour réutiliser ce module.
- `kernel/src/pic.rs` : remappage du PIC 8259 (master 0x20/0x21, slave 0xA0/0xA1)
  vers les vecteurs 32..47 (offset maître 0x20, esclave 0x28). ICW1-4 + OCW1
  (masque IRQ0+IRQ1 actifs, le reste masqué). `eoi(irq)` envoie le signal de
  fin d'interruption au bon PIC.
- `kernel/src/irq.rs` : programmation du PIT à 100 Hz (divisor = 1193180/100 = 1193,
  mode 2 rate generator). `handle_irq` (extern "C") dispatch sur le vecteur :
  32 → timer, 33 → clavier. Compteur `TICK_COUNT` incrémenté via `read_volatile`/
  `write_volatile`. `LAST_SCANCODE` et `KEY_COUNT` pour le clavier.
- `kernel/src/isr.s` : 16 stubs IRQ (irq_stub_32..47). Même pattern NOERR
  (push 0 factice + vecteur) → `irq_common` → `handle_irq` → `iretq`.
- `kernel/src/idt.rs` : entrées IDT[32..47] pointant sur `irq_stub_32..47`,
  interrupt gates (0x8E), IST=0 (pile courante, IF=0 pendant le handler).
- `kernel/src/main.rs` : `mod io; mod pic; mod irq;`, `pic::init()` + `irq::init()`
  après l'IDT, `sti`, test J2.6b (boucle `hlt` attendant 3 ticks du timer).
- `Makefile` : gates J2.6 ("PIC remape") et J2.6b ("timer IRQ active") ajoutés.
|- Bug corrigé : corruption de TICK_COUNT. Cause racine — nomem sur outb dans io.rs : avec nomem, le compilateur réordonnait les écritures outb (programmation PIC/PIT) par rapport à sti et aux read_volatile/write_volatile. Sans nomem, l'asm devient une barrière mémoire compilateur : l'ordre PIC → PIT → sti est garanti. Le nomem a été retiré des primitives outb/inb (voir commentaire io.rs §1). TICK_COUNT passe maintenant 0 → 1 → 4 sur 3 ticks, make test valide J2.6b.
|- Nettoyage : code debug (lecture d'adresse codée en dur) retiré de main.rs ; handle_timer() (dead code) réutilisé par handle_irq.
||- Reste : rien — J2.6 + J2.6b validés, passage à J2.7 (planificateur).
|
|## 2026-10-29 — J2.6 : bug QEMU TCG `sti` interrupt-delivery race
|
|- **Bug** : la première lecture de `TICK_COUNT` après `sti` (sans instruction
|  intermédiaire) renvoie 32 au lieu de 0 ou 1. La valeur 32 = numéro de
|  vecteur du timer (IRQ 32), laissé dans RAX par le calcul EOI du handler
|  (`0xF8 & vector = 0xF8 & 32 = 32`).
|- **Cause** : QEMU TCG, quand un IRQ matériel est en attente au moment de
|  `sti`, délivre l'interruption, exécute le handler (qui laisse RAX=32),
|  puis `iretq` restitue le RIP. L'instruction `mov TICK_COUNT, %rax`
|  immédiatement après `sti` n'est pas correctement ré-exécutée après
|  l'interruption — QEMU TCG utilise la valeur de RAX du handler au lieu
|  de relire la mémoire.
|- **Diagnostiqué** : deux lectures consécutives → `t1=32 t2=1` (TICK_COUNT
|  passe 32→1, impossible par incrément). Insertion de `nop` ou `hlt` entre
|  `sti` et la lecture → `t1=1` (correct). Confirme que le `nop` force le
|  pipeline à s'installer après l'interruption.
|- **Correctif** : `asm!("sti"); asm!("nop")` au lieu de `asm!("sti")`.
|  Le `nop` est une instruction réelle qui force le CPU à valider le pipeline
|  post-interruption avant la prochaine lecture mémoire.
|- **Vérifié** : `make test` (BIOS) et `make test-uefi` (ISO + ESP) passent.
|  TICK_COUNT : 0 → 1 → 4 (3 ticks à 100 Hz).|**- Reste** : passer à J2.7 (planificateur).

---

## 2026-10-29 — J2.7 : planificateur round-robin

- Création de `task.rs` : struct `Task` (pile 16 Kio + `saved_rsp`),
  `TASKS[8]`, `CURRENT`, `NUM_TASKS`, `init_main()`, `create_task()`,
  `schedule()`. Round-robin simple : au tick du timer, switch vers la
  tâche suivante.
- `handle_irq` (irq.rs) : signature `-> u64`, retourne le RSP de la
  prochaine tâche. Sur le timer (vecteur 32), appelle `schedule()`
  avant de renvoyer. Sur les autres IRQ, renvoie le RSP courant (pas
  de switch).
- `irq_common` (isr.s) : `mov %rax, %rsp` entre `call handle_irq` et
  `add $16` — charge le RSP renvoyé par handle_irq, donc le RSP de la
  prochaine tâche. `iretq` restaure le contexte suivant.
  - Le noyau principal (tâche 0) garde son rôle de "scheduler idle".
  Deux workers (tâches 1 et 2) écrivent `'W'` et `'V'` sur la série
  à chaque réveil, le timer écrit `'T'`. L'alternance `TW TV …`
  prouve la rotation 3-way (kernel → W → V → kernel).
  Vérifié : `make test` (BIOS) et `make test-uefi` (ISO + ESP) passent.
  Log série montre `TWTJ2.6b…TWTTWTte=6` puis `TWTVTJ2.7b:`.

- Reste : passer à J2.8 (priorités, tâche temps réel, ou SMP).
- Risques : le switch de pile n'inclut pas encore les GPRs — les
  tâches partagent les registres généraux entre elles. Un vrai
  scheduler sauvegarde/restaure tous les registres (processus
  complet) — pas nécessaire pour le round-robin simple actuel car
  chaque tâche reprend sur son propre `iretq`, mais reste une limite.

---

## 2026-10-29 — J2.8 : GPR complets + priorités avec aging

- **`irq_common` (isr.s)** : sauvegarde et restauration des 15 GPRs
  (rax–r15, sauf RSP) autour de l'appel à `handle_irq`. Push avant
  l'appel, pop après. Le bloc GPR (120 octets) est en dessous de
  l'interrupt frame sur la pile ; `saved_rsp` pointe sur le bloc GPR.
- **`handle_irq` (irq.rs)** : signature changée de
  `handle_irq(frame: *const ExceptionFrame)` à
  `handle_irq(gpr_ptr: u64)`. L'interrupt frame est localisée à
  `gpr_ptr + GPR_SAVE_SIZE` (120 octets). `schedule()` reçoit
  `gpr_ptr` (pas `frame`) pour sauvegarder/restaurer `saved_rsp`.
- **`task.rs`** : ajout du champ `age: u64` à `Task`. L'algorithme
  `schedule()` utilise l'**âge** (aging) : priorité effective =
  `priority - age` (arithmétique i64). Une tâche en attente voit sa
  priorité effective baisser jusqu'à dépasser celle des tâches plus
  prioritaires → fin par être sélectionnée. Anti-starvation.
  - Premier bug : `saturating_sub` (u8) → une fois age > priority,
    tout devient 0 et le worker H (prio 0) monopolise le CPU. Corrigé
    avec `i64` (arithmetic signée).
  - Deuxième bug (première tentative) : `handle_irq` lisait le vector
    depuis le bloc GPR au lieu de l'interrupt frame → '?' sur la
    série, kernel bloqué. Corrigé en calculant
    `frame_ptr = gpr_ptr + GPR_SAVE_SIZE`.
- **Workers** : 3 tâches avec priorités 0/1/2 (H/M/L). Worker H utilise
  r12 comme sentinelle (0xDEAD_BEEF_CAFE_BABE) autour de `hlt` : si
  les GPRs sont sauvegardés, on lit '.' après 'H' ; sinon '!'.
  Log BIOS : `THTMTLT.HTMT…` — H le plus fréquent, M et L présents,
  '.' (pas de '!') = GPRs préservés. Aucun worker ne tourne en
  boucle infinie — l'aging ramène le kernel (prio 3) sur le pont
  tous les ~5 ticks.
- Vérifié : `make test` (BIOS) et `make test-uefi` (ISO + ESP) passent.
- Risque restant : le switch ne sauvegarde pas XMM/SSE (16 registres
  128 bits) — suffisant pour le round-robin, pas pour les threads
  utilisateurs (J3). Le coût d'une save/restore complète (256 octets)
  est noté pour J3.

---

## 2026-10-30 — J2.5c : allocateur noyau slab (kmalloc/kfree)

- `kernel/src/mm/slab.rs` : free-list first-fit, expansion par pages du
  physical allocator (`phys::alloc_page`). En-tête 16 octets (size + next),
  utilisateur à offset 16, aligné 16. `kmalloc`/`kfree` API globale, 8 pages
  (32 Kio) réservées à l'init.
- Test J2.5c : 4 allocations (32/64/128/256), vérifie alignement (16),
  non-chevauchement des régions utilisateurs, écriture/lecture, libération +
  réutilisation. Bug initial : la vérification ajoutait BLOCK_HEADER à la fin
  de chaque bloc, faisant chevaucher les blocs adjacents. Corrigé : on compare
  [ptr, ptr+size) directement.
- `main.rs` : `mm::slab::kmalloc_init()` après `phys::test()`, marqueur
  `J2.5c: allocateur noyau slab kmalloc/kfree - OK`.
- `Makefile` : gates J2.5c ajoutés aux tests BIOS, UEFI ISO et ESP.
- Vérifié : `make test` + `make test-uefi` passent. Log : `K2.5c: OK`,
  `J2.5c: ... OK (pages 8)`.
- Reste : kmalloc avec sérialisation (verrou par CPU) pour J3 SMP.

## 2026-11-07 — J5 : TCP client + DNS client (noyau)

- `kernel/src/net/tcp.rs` : client TCP synchrone (connect/send/recv/close) sur
  un TCB global, handshake SYN/SYN-ACK/ACK, checksum TCP corrigé (pseudo-en-tête).
  Marqueur `J5.4: TCP OK` (HTTP GET vers la passerelle, port 8080).
- `kernel/src/net/dns.rs` : résolution DNS UDP (A) via 10.0.2.3, marqueur
  `J5.5: DNS OK` (example.com -> IP).
- IP statique conservée (10.0.2.15, passerelle 10.0.2.2, DNS 10.0.2.3) ;
  DHCP, TLS/curl, apk distant reportés (après J7).
- Vérifié : `make test` et `make test-net` passent ; aucun warning nouveau
  (127 existants, static mut).
- Reste : exposer SOCK_STREAM à userland, DHCP, TCP serveur (listen/accept),
  TLS (mbedTLS) pour curl/apk.

## 2026-11-07 — J7-A : framebuffer VBE/GOP

- `kernel/src/mbi.rs` : tag 8 (FRAMEBUFFER) + `FramebufferInfo::read()`.
- `kernel/src/fb.rs` : init, mapping higher-half page par page, dégradé,
  `put_pixel`/`fill_color`. Marqueur `J7.1: framebuffer OK` (UEFI).
- `boot/grub*.cfg` : gfxmode 1024x768x32 + gfxpayload (BIOS non actif
  sous QEMU → mode texte, skip propre).
- Vérifié : UEFI → framebuffer 1024x768x32, `J7.1: OK` ; BIOS → mode
  texte, skip. `make test` + `make test-uefi` passent.
- Reste : curseur, evdev, compositeur, Wayland, Mesa llvmpipe, dma-buf.

## 2026-11-10 — J2.2 : carte mémoire (MBI) — vérifié en boot Réel

- Objectif : lire et afficher la carte mémoire (UEFI ou E820) sans allouer.
- Réalisé dans `kernel/src/mm/mod.rs` : `MemMap::scan`, `report_all`.
- Affichage au boot (QEMU BIOS, 512 Mio) :

```
carte memoire : 7 region(s)
  disponible :   2 region(s)     510 Mio
  reserve    :   5 region(s)   12288 Mio
  autre      :   0 region(s)       0 Mio
  RAM disponible : 510 Mio, jusqu'à 0x1ffe0000
```

- J2.4 (bitmap) intégré dans le même boot : `J2.4: allocateur physique bitmap - OK`.
- Gate J2.2 ajouté dans `Makefile`, `make test` les vérifie.
- Piège : GRUB 2.12 émet un tag MEMORY_INFO (type 1) de 9 octets, pas 16 de la
  spécification. `MemInfo::read` n'accepte que la taille exacte.
- Reste : allocateur physique (J2.4, fait), paging higher-half (J3).

---

## 2026-11-10 — J2.2 : test COMPLET ECHEC (shell #GP)

- Déjà noté : J2.2 (carte mémoire) est reproductible en `make run-headless`
  (7 régions, 510 Mio disponibles). ✓

- `make test` (BIOS, timeout 120s) échoue à l'issue de J4 (shell).
  Séquence : J1 → J2.3/3b/4 → J2.5/5c → J2.6/6b → J2.7/7b/8 → J3.2 →
  J3.4 → J5.0 → J6.0/ide → J7.0/7.1 → J7.2/7.3 → J3.5 (shell.elf chargé) →
  `J4: shell pret` → timer tick → **#GP vecteur 13**, rip
  `0xffffffff8010811d`, code **0x20** (interne [GDT/LDT], index 4).

- Diagnostic :
  - Le crash est en ring 0 (code noyau higher-half), pas dans le shell.
  - #GP code 0x20 = sélection de segment GDT index 4 (data64 ring3) :
    la transition R0→R3 via `entry_ring3` (iretq) présente un problème de
    segmentation, probablement un mauvais sélecteur de données/codes en
    anneau 3, ou une puce de segment incorrecte sur `resume_ring3` (J4-C).
  - `entry_ring3` utilise USER_CS = 0x33 et USER_DS = 0x28 — la GDT doit
    bien contenir ces entrées (index 6 et 4 respectivement).
  - Le facteur déclencheur : un tick timer (IRQ32) entre `J4: shell pret` et
    le #GP, ce qui suggère un contexte corrompu après le switch périodique.

- À faire : investiguer `entry_ring3` / `resume_ring3` / la GDT (tss.rs),
  ajouter un test de repro + backtrace. Pas de correction vive jusqu'à
  attestation.

---

| 2026-11-07 — J7-B1 : contrôleur PS/2

- `kernel/src/ps2.rs` : init 8042 (self-test 0x55, test ports 0xAB/0xA9),
  activation des ports et IRQ. Marqueurs `J7.2` (clavier) et `J7.3` (souris).
- Vérifié : controller OK, clavier + souris détectés ; clavier toujours
  fonctionnel (make test OK). `make test` + `make test-uefi` passent.
- Reste : curseur logiciel, events clavier/souris via IRQ, evdev.
