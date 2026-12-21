# État actuel du projet XILI

Mis à jour après la mise en conformité de la barre haute avec
`docs/DESIGN.md` §10.1. Voir les sections ci-dessous pour les résultats
datés et l'historique.

## Barre haute du bureau (P1) — 2026-12-20

- Le bureau suit maintenant la structure gelée §10.1 : **une seule barre
  en haut** (emblème + `XILI` à gauche, puces de tâches au centre avec
  filet `primary` sur l'active, thème + horloge RTC à droite) ; le
  panneau latéral et le dock que §10.1 refuse ont été supprimés.
- Nouveaux fichiers : `kernel/src/rtc.rs` (horloge CMOS), 
  `assets/logo/xili-embleme.rgb` + `tools/mk-embleme.py` (emblème 24 px).
- Interactif : clic sur puce = fenêtre au premier plan, clic sur la
  bascule = thème clair/sombre (jetons §4.3), horloge rafraîchie à la
  seconde depuis le handler timer.
- Porte `make test-barre` ajoutée (Test 7 de l'automation) : elle exige
  la bande `surface` + filet, l'emblème, l'horloge et **l'absence** de
  panneau/dock. Suite complète : `test`, `test-uefi`, `test-wm`,
  `test-j7-logo`, `test-j7-cursor`, `test-uefi-hybrid`, `test-desktop`,
  `test-barre` → 8/8 OK.
- Suites : P2 (fenêtres §10.2/§10.5 : contrôles en bas à droite,
  glisser/redimensionner, lisière), P3 (menu XILI + popover §10.7 avec
  les indicateurs), P4 (mosaïque §10.6), P5 (thème clair complet +
  mouvement §7).

## ISO unique (fusion BIOS/UEFI)

- `make iso` produit `xili.iso` : une ISO hybride unique (BIOS + UEFI) avec un
  menu GRUB à deux entrées — « bureau (défaut) » et « shell (texte) ». L'initrd
  fusionné contient l'initrd de référence + `desktop.elf` ; le noyau compilé
  `XILI_USERLAND=auto` choisit le userland au boot (bureau si framebuffer,
  sinon shell). `make iso-text` construit la variante de test (entrée shell
  par défaut).
- `make test-desktop` : **réussi** sous QEMU en UEFI/GOP et BIOS/VBE. Les deux
  chemins vérifient la capture 1024×768, le logo et les six icônes userland.
- L'en-tête Multiboot2 demande maintenant le framebuffer 1024×768×32,
  facultativement. Si le BIOS ne propose pas VBE, le noyau démarre `shell.elf`
  au lieu de faire échouer `desktop.elf`.
- `BOOTX64.EFI` reste non signé : Secure Boot doit être désactivé pour le
  chemin UEFI. Le chemin BIOS testé n'utilise pas Secure Boot.

## Vérifié le 2026-12-19

- `make test-busybox`, `test-busybox-exit`, `test-alpine` : **réussis** après
  la correction `a4a2b96` (le passage PT_TLS ne réapplique le TLS que s'il
  n'est pas couvert par un PT_LOAD ; avant, la réécriture du TLS déjà chargé
  corrumpait les données et la libc appelait un pointeur nul).
- `make test-j7-logo` : **réussi** (100 % sur le cœur du splash) à condition
  de ne plus effacer le splash dans `desktop_chrome` et de vérifier le cœur
  de l'image, le bureau dessinant barre/panneau/dock par-dessus.
- `make test-j7-cursor` : **réussi** après mise à jour de la porte : le bureau
  déplace/warp le pointeur et laisse une trace de l'ancienne position, la
  porte vérifie donc le composant du nouveau curseur à la position attendue
  et la disparition d'un autre composant (l'ancienne).
- `make test-desktop` : **réussi** (six fenêtres/icônes), splash conservé
  comme fond.


Mis à jour le 2026-12-18 après la première capture d'une session graphique userland.

## Vérifié le 2026-12-18

- `make test-desktop` : **réussi** sous QEMU/OVMF en 1024×768. Le splash XILI
  reste visible et `desktop.elf`, exécuté en ring 3, crée six fenêtres de
  40×40 par `/dev/wm` puis en dessine le contenu (fond + icône 17×17 à
  (7,19), donc entièrement sous la barre de titre de 18 px). La porte vérifie
  les six créations, les douze `DRAW_FILL`, les six couleurs d'icône dans la
  capture `/tmp/xili-desktop-screen.png` et le marqueur final du client.
  Fenêtres 31×31 : la porte échouait (icône masquée par la barre de titre,
  `DRAW_FILL` de 40×40 rejeté « région invalide ») — corrigé en 40×40 dans
  `tools/desktop.s`.
- C'est une première session graphique de démonstration, pas encore un bureau
  complet : les surfaces du gestionnaire de fenêtres dépassant une page ne
  passent pas dans l'allocateur slab actuel. Les icônes sont donc petites et
  sans libellés visibles; barre, panneau et dock attendent l'allocation
  multi-page des surfaces et le rendu de texte.
- `kernel/src/wm.rs` corrige aussi le stride de copie : `pitch` est en octets,
  tandis que l'index de destination `u32` doit avancer selon la largeur en
  pixels.

## Vérifié le 2026-12-17

- `make test-musl-cat` : **réussi** avec BusyBox statique musl 1.36.1 fourni
  par `/tmp/busybox-musl`. `cat /hello.txt` lit le fichier ext2, sans faute
  de page à `0x658880`; la trace syscall temporaire a été retirée.
- `make build` passe avec le loader `PT_TLS` et la page TLS de compatibilité.
- `make test-busybox` avec BusyBox glibc échoue actuellement au retour en
  userland, avec une faute d'exécution à RIP 0. Ce chemin doit être isolé
  séparément; le test musl ciblé passe.

## Résumé

XILI est un noyau x86-64 Rust `no_std` qui démarre sous GRUB Multiboot2,
initialise la mémoire, les interruptions, un ordonnanceur élémentaire, le
VFS et des pilotes de démonstration. Il atteint un shell utilisateur
minimal. Ce n'est pas encore un OS utilisable comme système de bureau.
`assets/busybox` est présent. Le smoke test `sh -c 'echo …'` et le retour
`exit 42` passent. Le comportement de `ls` reste à confirmer : sa porte de
test actuelle accepte un marqueur même si le processus affiche ensuite un
diagnostic de blocage. Le mode interactif et un environnement Unix complet
ne sont pas validés.

## Vérifié le 2026-12-16

- `make test-j7-logo` : **réussi** sous QEMU/OVMF. La capture 1024×768
  correspond à 100 % au logo complet (emblème + « XILI ») de la variante
  sombre du PDF. Le splash reste visible sans pointeur par-dessus.
- L'image est extraite du PDF par `tools/mk-splash.py`, embarquée en RGB 24
  bits (`assets/logo/xili-splash.rgb`) puis centrée par le framebuffer. En
  BIOS texte, le framebuffer est absent et le splash est ignoré.
- `make test-busybox-exit` : **réussi**. `busybox sh -c 'exit 42'` remonte
  bien le code 42 au noyau.
- `make test-busybox-ls` : **porte non concluante**. La cible affiche
  `TEST OK` parce qu'elle cherche `ls_marker`; le journal
  `/tmp/xili-bl.log` contient ensuite un diagnostic de blocage. La sortie
  réelle de `ls` et sa terminaison propre ne sont donc pas validées.
- `make test-fork3` : **réussi 10/10** (après la correction de la pile de
  retour ring 0 dans `isr.s` et le recopiage frais d'OVMF_VARS dans le
  Makefile). Le probe imprime K0→K4 (PID du parent, statut 42) sans
  exception.
- Relancés le 2026-12-16 : `make test`, `make test-uefi` (ISO et ESP),
  `make test-storage`, `make test-ahci`, `make test-net`, `make test-j4a`,
  `make test-j7-cursor`, `make test-wm`, `make test-busybox`,
  `make test-busybox-exit` et `make test-alpine` passent. `make
  test-busybox-ls` reste non concluant (porte au marqueur).
- Les changements de `Makefile` et `kernel/src/{idt.rs,isr.s,main.rs,mm/paging.rs,syscall.rs}` sont validés par la suite ci-dessus et commités ; `tools/ls_marker` est un fixture de test.

## Éléments validés antérieurement

- État historique (vérifié précédemment) : `make test` atteint les gates
  BIOS documentées et `make test-uefi` démarre depuis l'ISO UEFI et l'image
  ESP. Ces deux suites n'ont pas été relancées le 2026-12-16.
- `make test-storage` : lecture/écriture de test IDE + ext2 réussie.
- `make test-storage` : montage explicite de la racine ext2, lookup/lecture de
  `/hello.txt` et découverte via `getdents64` passent (`J6.2b`, `J6.3`, `J6.4`).
- Correction linker : LLD donnait une borne `_kend` au début du noyau; la
  réservation physique omettait les pages kernel et `paging::build()` les
  écrasait. Les limites BSS sont dérivées de `ADDR(.bss)`/`SIZEOF(.bss)`.
- Correction ELF : l'auxv se termine par une paire `AT_NULL` et fournit
  `AT_RANDOM`; `busybox sh -c` passe maintenant son smoke test.
- `make test-net` : carte virtio-net détectée (ce test ne valide pas à lui
  seul DNS, TCP, TLS ni l'accès Internet depuis un processus utilisateur).
- `make test-j7-cursor` : curseur framebuffer 1024×768 déplacé en QEMU,
  amplitude vérifiée pixel par pixel.
- `make test-busybox` : BusyBox statique démarre `sh -c` et son builtin `echo`,
  qui écrit le marqueur attendu avec les interruptions ring 3 activées. Le test utilise un initrd
  temporaire sous `/tmp` et ne modifie pas l'initrd par défaut.
- Correction : les chaînes `argv` sont maintenant après la table initiale
  sur la pile. Elles ne sont plus écrasées par la croissance de pile de
  BusyBox. Le test n'échange plus `kernel/src/main.rs` contre un fichier
  alternatif et le laisse intact même si l'exécution échoue.
- Correction récente : `translate`/`unmap_page` parcourent désormais les
  tables via l'alias higher-half, stable même lorsque l'ELF remplace des
  mappings bas; `mprotect` conserve le bit USER. `make test` passe après
  ces changements.
- Fix ABI syscall (2026-12-12) : le stub `syscall_entry` écrasait le r15
  utilisateur avec l'RSP et ne le restaurait pas (r15 est callee-saved).
  Corrigé dans `kernel/src/isr.s` (sauvetage `syscall_user_r15` +
  restauration avant `sysret`). Preuve : probe_regs montre rbx/rbp/r12-r15
  conservés après un `write`; `make test` vert. Commit 0b336d6.
- Le statut historique indiquait un plantage des binaires statiques sur le
  chemin `exit`. La porte ajoutée depuis valide maintenant `exit 42` pour
  BusyBox; cela ne prouve pas encore le retour général de `main` pour des
  programmes glibc. `ls` reste non validé (voir les résultats ci-dessus).
- `make test` et `make test-storage` passent après la correction; 148
  avertissements Rust restent présents.
- J7.4 : le test ne vérifiait plus que le parcours nominal — `wm_demo`
  écrivait son marqueur même si DRAW_FILL/POLL/QUIT avaient échoué.
  Ajout d'un marqueur final `WM_DEMO_PROTOCOL_OK` écrit seulement après
  le QUIT (tools/wm_demo.s), et `tools/test-wm.py` vérifie maintenant
  les 4 commandes **et** la trace de fin de processus. Le test négatif
  (POLL supprimé) échoue bien, donc la porte est réelle.
- Note build : `make test-wm` passe, mais un `cargo build --release`
  isolé échoue en lien (`R_X86_64_32`, `.bootrodata`, linker.ld:84).
  Le Makefile passe par `RUSTFLAGS` avec `-C link-arg=-no-pie` ; le
  rebuild direct sans ces flags casse. À vérifier si le noyau change.
- Boot matériel réel (2026-12-20) : un portable UEFI ne chargeait pas
  `xili.iso` — GRUB s'arrêtait avec « serial port 'com0' isn't found »,
  « WARNING: no console will be available to OS » puis « no suitable
  video mode found ». Cause : `boot/grub.cfg` forçait `terminal_output
  serial` (pas de port COM) et ne chargeait aucun pilote image ; le
  module multiboot2 UEFI ne dépend que de `video`, pas de `efi_gop`
  (en BIOS il dépend de `vbe`, d'où le succès sous QEMU). Corrigé :
  `insmod all_video` + gfxterm avec repli console texte, console série
  en `if` optionnelle ajoutée par `--append`. Porte `make
  test-uefi-hybrid` (xili.iso sous OVMF : noyau + framebuffer exigés,
  erreurs GRUB interdites) ajoutée et branchée dans
  `automatiser_construction.sh` ; `make test`, `test-uefi` (ISO + ESP),
  `test-wm`, `test-desktop` et la nouvelle porte passent. Reste à
  confirmer sur le matériel physique.

## État pratique des jalons

| Domaine | État observé | Manque principal |
|---|---|---|
| Boot BIOS/UEFI | Fonctionne dans QEMU | Chargeur GRUB, pas d'essai matériel réel |
| Mémoire/interruptions | Gates QEMU passent, isolation J2.9 validée (PML4 par tâche) | allocateur buddy, UEFI maison, durcissement |
| Processus/shell | ELF de test, shell minimal et préemption documentés; BusyBox `exit 42` passe, fork/wait4 passe (test-fork3 10/10) | `ls` n'a pas de porte fiable; shell interactif et comportement général de sortie à valider |
| Userland Linux | Partiel : BusyBox `sh -c`, `exit 42` et lecture de fichier ext2 documentés | `ls` n'a pas de porte fiable; Alpine complète et shell interactif absents/non validés |
| Réseau | Détection et pilotes/protocoles partiels | test-net ne couvre que la détection; pas de réseau utilisateur complet/TLS |
| Stockage | IDE + ext2 monté explicitement comme racine, lookup/lecture et `getdents64` VFS passent; lecture DMA AHCI (SATA port 0) validée sous QEMU (`make test-ahci`, J6.5) | Permissions, erreurs disque, écriture AHCI, NVMe, matériel réel |
| Graphique/entrée | framebuffer GOP, curseur logiciel, PS/2, `/dev/wm`, première session userland à six icônes et barre haute §10.1 (emblème, puces, thème, horloge RTC) validés sous QEMU | grandes surfaces multi-page, texte, contrôles de fenêtre, vsync, animations, Wayland, DRM/KMS et GPU accéléré |
| Compatibilité Windows | expérimental/inachevé | chargeur PE ≠ Wine; pas de Win32 fonctionnel |
| Matériel réel | non validé | USB, ACPI complet, audio, Wi-Fi, pilotes et installation |

## Priorités conseillées

1. Automatiser des tests fonctionnels séparés pour ELF/syscalls, VFS,
   evdev et protocoles réseau; éviter que la détection matérielle soit
   présentée comme une validation fonctionnelle.
2. Finir le stockage de base : gérer les erreurs E/S et revalider la
   persistance après redémarrage.
3. Réparer la porte `ls` pour vérifier la sortie et la terminaison, puis
   valider le shell interactif et les processus multiples.
4. Stabiliser mémoire, processus, signaux, fichiers et sockets avant
   d'entamer Wine ou un bureau Wayland.
5. Étendre les surfaces du gestionnaire de fenêtres au-delà d'une page,
   ajouter le rendu de texte, puis connecter les événements clavier/souris
   à des éléments interactifs du bureau. La capture actuelle valide les
   icônes et le logo sous QEMU/OVMF, pas encore une session utilisable.

