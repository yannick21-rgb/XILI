# XILI

Noyau x86-64 écrit en Rust, compatible ABI Linux, destiné à réutiliser
l'écosystème existant (musl, Alpine, Wayland, Mesa, Wine).

> Nom : **XILI**.

---

## État actuel

Le noyau démarre en BIOS et UEFI sous QEMU. Les tests documentés couvrent
la mémoire, les interruptions, l'ordonnanceur, un shell ELF minimal, le
stockage IDE/ext2 de démonstration, la détection virtio-net et le curseur
graphique sous OVMF. `make test-musl-cat` valide maintenant BusyBox musl
`cat /hello.txt` sur ext2. `fork/wait4` passe (`make test-fork3`, 10/10) ; le
test actuel de `ls` reste non concluant et le smoke test BusyBox glibc échoue
au retour en ring 3. XILI n'est pas encore un système de bureau : le réseau
utilisateur et le stockage racine restent incomplets. Voir
[project_state.md](project_state.md) pour les résultats datés et les limites.
Voir aussi [docs/ROADMAP.md](docs/ROADMAP.md) pour les jalons prévus.

```
XILI - noyau x86-64 (Rust)
--------------------------------------
magic multiboot2 : 0x36d76289
adresse mbi      : 0x001004e8
Boot multiboot2  : OK

J1: noyau charge, mode long actif, console OK.
```

---

## Prérequis

| Outil | Rôle |
|---|---|
| `rustc` + `cargo` (stable) | compilation du noyau |
| `qemu-system-x86_64` | exécution |
| `grub-mkrescue`, `xorriso`, `mtools` | fabrication de l'ISO |
| `make` | pilotage |

Aucune dépendance externe (crate) n'est nécessaire : le noyau est
entièrement `no_std` et n'utilise que `core`.

---

## Commandes

```bash
make build        # compile le noyau
make iso          # xili.iso unique hybride (BIOS + UEFI) : bureau par
                  # défaut, entrée « shell » en second
make iso-text     # ISO de test : entrée par défaut « shell » (portes texte)
make esp          # construit xili-esp.img (UEFI, vraie ESP)
make run          # boote xili.iso dans QEMU (affichage + série)
make run-headless # boote sans affichage (série dans le terminal)
make run-uefi     # boote xili.iso sous OVMF (UEFI)
make run-esp      # boote l'ESP sous OVMF
make test         # BIOS : mémoire, tâches, shell et PS/2
make test-uefi    # UEFI : ISO de test + ESP sous OVMF
make test-uefi-hybrid # UEFI : xili.iso hybride (bureau) sous OVMF
make test-storage # IDE/ext2 de démonstration
make test-net     # détection de virtio-net seulement
make test-wm      # protocole /dev/wm de bout en bout (J7.4)
make test-barre   # barre haute du bureau — gate P1 (DESIGN.md §10.1)
make test-j7-cursor # déplacement du curseur sous QEMU/OVMF
make test-desktop # session graphique userland : logo + icônes, GOP et VBE
make test-j7-logo # vérifie le logo XILI sous QEMU/OVMF
make test-busybox # smoke test BusyBox sh -c + echo
make test-busybox-exit # BusyBox sh -c 'exit 42'
make test-musl-cat # BusyBox musl: cat /hello.txt depuis ext2
make test-busybox-ls # porte expérimentale, résultat non concluant
make test-fork3   # sonde fork/wait4 (pid + statut 42)
make clean
```

---

## Arborescence

```
os/
├── Cargo.toml              # workspace
├── Makefile                # build, ISO, QEMU, test
├── .cargo/config.toml      # cible de compilation
├── boot/grub.cfg           # configuration GRUB (BIOS + UEFI, menu bureau/shell)
├── tools/mk-esp.sh         # construit une ESP UEFI bootable
├── tools/initrd-add.py     # fusionne desktop.elf dans l'initrd
├── kernel/
│   ├── Cargo.toml
│   ├── linker.ld           # layout mémoire du noyau
│   └── src/
│       ├── main.rs         # point d'entrée Rust
│       ├── boot.s          # multiboot2 + passage en mode long
│       ├── console.rs      # sortie double (série + VGA)
│       ├── serial.rs       # UART 16550 (COM1)
│       └── vga.rs          # texte 80x25 à 0xB8000
└── docs/
    ├── ARCHITECTURE.md     # décisions structurantes
    ├── ROADMAP.md          # jalons J0 → J10
    ├── ABI.md              # contrat d'appels système
    ├── DESIGN.md           # identité visuelle et langage (proposition)
    ├── AI-WORKFLOW.md      # méthode de travail IA + humain
    └── JOURNAL.md          # une entrée par itération
```

---

## Chaîne de boot actuelle

```
BIOS   → GRUB depuis le MBR (multiboot2) → boot.s (32 bits)
UEFI   → GRUB depuis l'ESP (multiboot2)   → boot.s (32 bits)
          → tables de pages 1 Gio identity-mappées
          → PAE + LME + PG → mode long 64 bits
          → SSE activé → kernel_main(magic, mbi)
```

GRUB est utilisé **temporairement**. La cible est un chargeur UEFI
(Limine ou chargeur maison) au jalon J2 — GRUB UEFI ne sert ici qu'à
prouver que le noyau démarre sous un firmware UEFI.

---

## Règles du projet

1. **Tout commit doit booter.** `make test` est la porte d'entrée.
2. **Pas de dépendance non maîtrisée** dans le noyau.
3. **Une seule machine cible** à la fois pour le matériel réel.
4. **L'ABI Linux est le contrat** : toute décision qui s'en écarte doit
   être écrite dans `docs/ARCHITECTURE.md`.
5. **Licence** : GPLv2 pour le noyau (à confirmer), MIT/LGPL pour les
   bibliothèques internes.

---

## Prochaine étape

**État actuel : consolidation de J3/J4 et premier splash graphique.** Le noyau
dispose du boot BIOS/UEFI, de la mémoire virtuelle, des interruptions, d'un
ordonnanceur, d'un chargeur ELF et d'un sous-ensemble de l'ABI Linux. Sous
UEFI, le logo complet XILI apparaît au démarrage (`make test-j7-logo`). BusyBox
`sh -c` et `exit 42`
passent, et `fork/wait4` passe (`make test-fork3`, 10/10) ; `ls` n'est pas
encore validé par une porte fiable.
Le détail des résultats et la suite prioritaire sont dans
[project_state.md](project_state.md) et [docs/ROADMAP.md](docs/ROADMAP.md).
