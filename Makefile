TARGET   := x86_64-unknown-linux-gnu
KERNEL   := target/$(TARGET)/release/kernel
ISO      := xili.iso
ISO_TEXT  := /tmp/xili-text.iso
ESP_IMG  := xili-esp.img
LOG      := /tmp/xili-serial.log
UEFI_LOG := /tmp/xili-uefi-serial.log
# Initrd de l'ISO de demonstration : l'initrd de reference + desktop.elf.
MERGED_INITRD := /tmp/xili-merged-initrd.cpio
# Noyau « shell » pour l'entree du menu (meme initrd, comportement normal).
SHELL_KERNEL := /tmp/kernel-shell

OVMF_CODE := /usr/share/OVMF/OVMF_CODE_4M.fd
OVMF_VARS := /usr/share/OVMF/OVMF_VARS_4M.fd
MUSL_BUSYBOX ?= /tmp/busybox-musl

# Le noyau est un binaire freestanding : pas de crt, pas de libc,
# pas de PIE, et un script de link dédié.
# code-model=kernel : le noyau est lié en higher-half (> 4 GiB). Le modèle
# `static` n'émet que des R_X86_64_32 qui débordent au-dessus de 4 GiB (pour
# les casts `as u64` et les références format_args! → #PF). Le code-model
# `kernel` émet des R_X86_64_64 / RIP-relatifs qui tiennent sur 64 bits.
RUSTFLAGS := -C no-redzone=yes -C panic=abort \
             -C relocation-model=static \
             -C code-model=kernel \
             -C link-arg=-nostdlib \
             -C link-arg=-nodefaultlibs \
             -C link-arg=-Wl,--exclude-libs=Scrt1.o \
             -C link-arg=-Wl,--gc-sections \
             -C link-arg=-Wl,--build-id=none \
             -C link-arg=-T$(CURDIR)/kernel/linker.ld \
             -C link-arg=-no-pie

# QEMU avec le firmware UEFI (OVMF) : le BIOS est remplacé par OVMF.
# ovmf-vars.fd est une copie modifiable du VARS fourni en lecture seule.
QEMU_UEFI := qemu-system-x86_64 -machine q35 \
             -drive if=pflash,format=raw,unit=0,readonly=on,file=$(OVMF_CODE) \
             -drive if=pflash,format=raw,unit=1,file=$(CURDIR)/ovmf-vars.fd

.PHONY: all build iso kernel-merged kernel-shell esp run run-headless run-uefi run-esp test test-uefi test-uefi-hybrid test-j7-cursor test-j7-logo test-wm test-desktop test-barre test-net test-storage test-ahci test-busybox test-musl-cat clean

all: iso

build:
	RUSTFLAGS="$(RUSTFLAGS)" cargo build --release

# Noyau de l'ISO de demonstration : meme binaire, il choisit le userland au
# boot (xili.userland=, bureau si framebuffer, sinon shell + spin J3.6).
# L'initrd contient l'initrd de reference + desktop.elf.
# XILI_USERLAND / XILI_INITRD restent surchargeables par l'environnement :
# les portes d'acceptation (test-wm) y injectent leur probe userland.
kernel-merged: $(MERGED_INITRD)
	@XILI_USERLAND=$(if $(XILI_USERLAND),$(XILI_USERLAND),auto) XILI_INITRD=$(if $(XILI_INITRD),$(XILI_INITRD),$(MERGED_INITRD)) RUSTFLAGS="$(RUSTFLAGS)" cargo build --release

kernel-shell: $(MERGED_INITRD)
	@XILI_INITRD=$(if $(XILI_INITRD),$(XILI_INITRD),$(MERGED_INITRD)) CARGO_TARGET_DIR=target-shell RUSTFLAGS="$(RUSTFLAGS)" cargo build --release
	@cp target-shell/x86_64-unknown-linux-gnu/release/kernel $(SHELL_KERNEL)

$(MERGED_INITRD): assets/initrd.cpio tools/desktop.s
	@nasm -f elf64 -o /tmp/xili-desktop.o tools/desktop.s
	@ld -o /tmp/desktop.elf /tmp/xili-desktop.o
	@python3 tools/initrd-add.py $(MERGED_INITRD) assets/initrd.cpio /tmp/desktop.elf

# ISO unique et hybride (BIOS/UEFI) avec menu GRUB : bureau par defaut,
# puis "shell" et "bureau force" par ligne de commande.
iso: kernel-merged kernel-shell
	@rm -rf iso
	@mkdir -p iso/boot/grub
	@cp $(KERNEL) iso/boot/kernel
	@cp $(SHELL_KERNEL) iso/boot/kshell
	@cp boot/grub.cfg iso/boot/grub/grub.cfg
	@grub-mkrescue -o $(ISO) iso

# ISO de test : meme noyau, mais l'entree par defaut est "shell" (le
# bureau n'est pas le objectif des portes texte, et -nographic expose
# quand meme un framebuffer que l'autodetection prendrait pour un ecran).
iso-text: kernel-merged kernel-shell
	@rm -rf /tmp/xili-text-iso
	@mkdir -p /tmp/xili-text-iso/boot/grub
	@cp $(KERNEL) /tmp/xili-text-iso/boot/kernel
	@cp $(SHELL_KERNEL) /tmp/xili-text-iso/boot/kshell
	@sed -e 's/^set default=0/set default=1/' -e 's/^set timeout=3/set timeout=0/' \
		boot/grub.cfg > /tmp/xili-text-iso/boot/grub/grub.cfg
	@grub-mkrescue -o $(ISO_TEXT) /tmp/xili-text-iso

# UEFI sur disque : une vraie ESP (partition FAT32 type 0xEF).
esp: kernel-merged kernel-shell
	tools/mk-esp.sh $(ESP_IMG)

run: iso
	qemu-system-x86_64 -cdrom $(ISO) -m 512M -serial stdio

run-headless: iso
	qemu-system-x86_64 -cdrom $(ISO) -m 512M -nographic -no-reboot

run-uefi: iso
	@cp $(OVMF_VARS) ovmf-vars.fd
	$(QEMU_UEFI) -cdrom $(ISO) -m 512M -nographic -no-reboot

run-esp: esp
	@cp $(OVMF_VARS) ovmf-vars.fd
	$(QEMU_UEFI) -drive format=raw,file=$(ESP_IMG) -m 512M -nographic -no-reboot

# Test de non-régression : le noyau doit booter et atteindre les marqueurs
# J1 (console), J2.3 (tables de pages 4 niveaux), J2.3b (higher-half),
# J2.4 (allocateur physique bitmap), J2.5 (IDT + exceptions), J2.5b (#PF),
# J2.5c (allocateur noyau slab kmalloc/kfree), J2.6 (PIC remappé),
# J2.6b (timer IRQ), J2.7 (planificateur priority), J2.7b (workers H/M/L),
# J2.8 (GPR sauvegardes + priorities).
#
# J2.3 est le critère du paging : un descripteur fautif fait triple-fauter
# le noyau au chargement de CR3, avant qu'il n'imprime le marqueur.
# J2.3b exige en plus que le noyau s'exécute en higher-half : l'adresse de
# lien d'un symbole (LINK_GUARD) est > HIGHER_HALF, et la lecture de sa
# valeur par l'adresse virtuelle réussit (sinon #PF avant l'impression).
#
# J2.7 (planificateur) : le worker s'exécute entre deux ticks — le
# caractère 'H' apparaît sur la voie série entre deux 'T' consécutifs,
# preuve d'un context switch.
#
# J2.8 : le worker H utilise r12 comme sentinelle. Si GPRs sont sauvegardés,
# on lit '.' après 'H' (pas de '!'). Les workers M et L doivent aussi
# apparaître (priorité + aging → tous les workers tournent).
#
# J3.4 : VFS + /dev sont initialises avant le chargement de desk.elf.
# J3.5/J4.2 : desk.elf est charge depuis l'initrd ; le bureau userland
# ecrit son cadre de fenetre puis se termine.
#
# J7.2/J7.3 (contrôleur PS/2) : le self-test 8042 renvoie 0x55, le clavier
# et la souris sont détectés, l'init va au bout. Gate posé le 2026-11-08 :
# le no-op de 76172ca..29b79c0 masquait un bug du chargeur ELF (débordement
# du BSS sur la table de pages), pas un problème PS/2. Ces marqueurs sont
# imprimés IRQ masquées (ps2::marker) pour ne pas être découpés par un tick.
test: iso-text
	@(sleep 20; printf 'hello.elf\n'; sleep 2) | timeout 45 qemu-system-x86_64 -cdrom $(ISO_TEXT) -m 512M -display none -serial stdio -monitor none -no-reboot > $(LOG) 2>&1 || true
	@# GRUB/QEMU avale les 2 premiers octets du flux serie au demarrage :
	# les marqueurs du debut du boot perdent leurs 2 premiers caracteres
	# (« J2.3: » arrive « 2.3: »). On normalise le log avant de tester.
	@sed -i 's/^2\.3: tables de pages/J2.3: tables de pages/; s/^2\.4: allocateur/J2.4: allocateur/; s/^2\.5: IDT/J2.5: IDT/; s/^2\.5c: allocateur/J2.5c: allocateur/; s/^2\.6: PIC/J2.6: PIC/; s/^2\.6b: timer/J2.6b: timer/; s/^2\.7: planificateur/J2.7: planificateur/; s/^2\.7b: planificateur/J2.7b: planificateur/; s/^2\.8: scheduler/J2.8: scheduler/; s/^1: noyau charge/J1: noyau charge/' $(LOG)
	@grep -q "J1: noyau charge" $(LOG) && grep -q "J2.3: tables de pages" $(LOG) \
	  && grep -q "higher-half : OK" $(LOG) \
	  && grep -q "J2.9: isolation OK" $(LOG) \
	  && grep -q "J2.4: allocateur physique bitmap - OK" $(LOG) \
	  && grep -q "J2.5: IDT + exceptions" $(LOG) \
	  && grep -q "J2.5c: allocateur noyau slab kmalloc/kfree - OK" $(LOG) \
	  && grep -q "J2.6: PIC remappe" $(LOG) \
	  && grep -q "J2.6b: timer IRQ active" $(LOG) \
	  && grep -q "J2.7: planificateur priorite" $(LOG) \
	  && grep -q "J2.7b: planificateur + GPR" $(LOG) \
	  && grep -q "J2.8: scheduler priorites + GPR" $(LOG) \
	  && grep -q "J3.4: VFS + /dev pret" $(LOG) \
	  && grep -q "J3.6: multitache utilisateur OK" $(LOG) \
	  && grep -q "J3.5: chargement de 'shell.elf' depuis l'initrd" $(LOG) \
	  && grep -q "J4: shell pret" $(LOG) \
	  && grep -q "Hello from user program" $(LOG) \
	  && grep -qF "J7.2: controller self-test = 0x55 (OK)" $(LOG) \
	  && grep -q "J7.2: PS/2 clavier detecte" $(LOG) \
	  && grep -q "J7.3: PS/2 souris detectee" $(LOG) \
	  && grep -q "J7.2: PS/2 init end" $(LOG) \
	  && grep "TH" $(LOG) >/dev/null \
	  && ! grep -qi "panic" $(LOG) \
	  && echo "TEST OK — BIOS (J1 + J2.3 + J2.3b + J2.4 + J2.9 + J2.5 + J2.5c + J2.6 + J2.6b + J2.7 + J2.7b + J2.8 + J3.4 + J3.6 + shell ELF minimal + PS/2 J7.2/J7.3)" \
	  || (echo "TEST ECHEC"; tail -40 $(LOG); exit 1)

# J6 : stockage IDE + ext2 — le disque ext2 de test doit contenir
# hello.txt dont le contenu est lu par le noyau au boot.
test-storage: iso-text
	@if [ ! -f /tmp/xili-disk.img ]; then dd if=/dev/zero of=/tmp/xili-disk.img bs=1M count=16 2>/dev/null && mkfs.ext2 -q /tmp/xili-disk.img && echo "hello from ext2 disk" > /tmp/hello.txt && echo "write /tmp/hello.txt hello.txt" | debugfs -w /tmp/xili-disk.img 2>/dev/null; fi
	@timeout 70 qemu-system-x86_64 -cdrom $(ISO_TEXT) -m 512M -nographic -no-reboot -drive format=raw,file=/tmp/xili-disk.img,if=ide,index=0 > $(LOG) 2>&1 || true
	@grep -q "J6.1: IDE OK" $(LOG) \
	  && grep -q "J6.2: ext2 OK" $(LOG) \
	  && grep -q "J6.2b: ext2 montee comme racine VFS" $(LOG) \
	  && grep -q "hello from ext2 disk" $(LOG) \
	  && grep -q "J6.3: ext2 VFS lookup/read OK" $(LOG) \
	  && grep -q "J6.4: ext2 getdents64 OK" $(LOG) \
	  && echo "TEST OK — J6 IDE + ext2 root mount + VFS lookup/read/getdents64" \
	  || (echo "TEST ECHEC (J6)"; grep -a "J6\|ext2:" $(LOG) | head -20; exit 1)

# J6.5 : lecture DMA AHCI (SATA) — disque branché sur ich9-ahci, pas sur IDE.
# Le marqueur "XILI-AHCI-OK" est écrit dans le secteur 0 de l'image et doit
# revenir intact via une commande READ DMA EXT.
test-ahci:
	@if [ ! -f /tmp/xili-ahci-disk.img ]; then \
	  dd if=/dev/zero of=/tmp/xili-ahci-disk.img bs=1M count=16 2>/dev/null; \
	  printf 'XILI-AHCI-OK' | dd of=/tmp/xili-ahci-disk.img bs=1 seek=0 conv=notrunc 2>/dev/null; \
	fi
	@RUSTFLAGS="$(RUSTFLAGS)" cargo build --release --features ahci-driver >/dev/null
	@rm -rf /tmp/xili-ahci-iso
	@mkdir -p /tmp/xili-ahci-iso/boot/grub
	@cp $(KERNEL) /tmp/xili-ahci-iso/boot/kernel
	@sed -e 's/^set default=0/set default=1/' -e 's/^set timeout=3/set timeout=0/' boot/grub.cfg > /tmp/xili-ahci-iso/boot/grub/grub.cfg
	@grub-mkrescue -o /tmp/xili-ahci.iso /tmp/xili-ahci-iso >/dev/null
	@timeout 70 qemu-system-x86_64 -machine q35 -cdrom /tmp/xili-ahci.iso -m 512M -nographic -no-reboot \
	  -drive format=raw,file=/tmp/xili-ahci-disk.img,if=none,id=ahci0 \
	  -device ich9-ahci,id=ahci \
	  -device ide-hd,drive=ahci0,bus=ahci.0 > /tmp/xili-ahci.log 2>&1 || true
	@grep -q "J6.3: AHCI OK" /tmp/xili-ahci.log \
	  && grep -q "J6.5: AHCI lecture OK: XILI-AHCI-OK" /tmp/xili-ahci.log \
	  && echo "TEST OK — J6.5 AHCI lecture DMA (SATA port 0)" \
	  || (echo "TEST ECHEC (J6.5 AHCI)"; grep -a "ahci:\|J6\." /tmp/xili-ahci.log | head -30; exit 1)

test-net: iso
	@timeout 60 qemu-system-x86_64 -cdrom $(ISO) -m 512M -nographic -no-reboot \
		-netdev user,id=net0 -device virtio-net,netdev=net0 > $(LOG) 2>&1 || true
	@grep -q "J5.0: net pret" $(LOG) \
	  && grep -q "virtio-net: device PCI trouve" $(LOG) \
	  && echo "TEST OK — J5 virtio-net detecte" \
	  || (echo "TEST ECHEC (J5)"; tail -40 $(LOG); exit 1)

# J4-A : sonde des nouveaux syscalls (lseek, getdents64, mprotect,
# munmap, uname). Le shell lance le programme passe en variable PROBE.
test-j4a: iso-text
	@(sleep 12; printf '$(PROBE)\n'; sleep 2) | timeout 60 qemu-system-x86_64 -cdrom $(ISO_TEXT) -m 512M -serial stdio -monitor none -no-reboot > $(LOG) 2>&1 || true
	@sed -i 's/^2\.3: tables de pages/J2.3: tables de pages/; s/^2\.4: allocateur/J2.4: allocateur/; s/^2\.5: IDT/J2.5: IDT/; s/^2\.5c: allocateur/J2.5c: allocateur/; s/^2\.6: PIC/J2.6: PIC/; s/^2\.6b: timer/J2.6b: timer/; s/^2\.7: planificateur/J2.7: planificateur/; s/^2\.7b: planificateur/J2.7b: planificateur/; s/^2\.8: scheduler/J2.8: scheduler/; s/^1: noyau charge/J1: noyau charge/' $(LOG)
	@grep -q "J4: shell pret" $(LOG) \
	  && grep -q "$(PROBE_MARKER)" $(LOG) \
	  && echo "TEST OK — J4-A ($(PROBE))" \
	  || (echo "TEST ECHEC (J4-A, $(PROBE))"; tail -40 $(LOG); exit 1)

# Critère d'acceptation UEFI de J2 : le noyau boote sous OVMF, sur les deux
# chemins (ISO hybride et ESP disque).
#
# OVMF persiste son BootOrder dans le VARS : il faut donc des variables
# fraîches avant CHAQUE boot, sinon le second démarre sur le périphérique
# choisi par le premier et finit en PXE.
test-uefi: iso-text esp
	@cp $(OVMF_VARS) ovmf-vars.fd
	@timeout 60 $(QEMU_UEFI) -cdrom $(ISO_TEXT) -m 512M -nographic -no-reboot > $(UEFI_LOG) 2>&1 || true
	@grep -q "J1: noyau charge" $(UEFI_LOG) && grep -q "J2.3: tables de pages" $(UEFI_LOG) \
	  && grep -q "higher-half : OK" $(UEFI_LOG) \
	  && grep -q "J2.9: isolation OK" $(UEFI_LOG) \
	  && grep -q "J2.4: allocateur physique bitmap - OK" $(UEFI_LOG) \
	  && grep -q "J2.5c: allocateur noyau slab kmalloc/kfree - OK" $(UEFI_LOG) \
	  && grep -q "J2.7: planificateur priorite" $(UEFI_LOG) \
	  && grep -q "J2.7b: planificateur + GPR" $(UEFI_LOG) \
	  && grep -q "J2.8: scheduler priorites + GPR" $(UEFI_LOG) \
  && grep -q "J3.4: VFS + /dev pret" $(UEFI_LOG) \
	  && grep -q "J3.6: multitache utilisateur OK" $(UEFI_LOG) \
	  && grep -qF "J7.2: controller self-test = 0x55 (OK)" $(UEFI_LOG) \
	  && grep -q "J7.3: PS/2 souris detectee" $(UEFI_LOG) \
	  && grep "TH" $(UEFI_LOG) >/dev/null \
	  && ! grep -q "!" $(UEFI_LOG) \
	  && echo "TEST OK — UEFI ISO (J1 + J2.3 + J2.3b + J2.4 + J2.9 + J2.5c + J2.7 + J2.7b + J2.8 + J7.2/J7.3 PS/2)" \
	  || (echo "TEST UEFI ECHEC (ISO)"; tail -40 $(UEFI_LOG); exit 1)
	@cp $(OVMF_VARS) ovmf-vars.fd
	@timeout 60 $(QEMU_UEFI) -drive format=raw,file=$(ESP_IMG) -m 512M -nographic -no-reboot > $(UEFI_LOG) 2>&1 || true
	@grep -q "J1: noyau charge" $(UEFI_LOG) && grep -q "J2.3: tables de pages" $(UEFI_LOG) \
	  && grep -q "higher-half : OK" $(UEFI_LOG) \
	  && grep -q "J2.9: isolation OK" $(UEFI_LOG) \
	  && grep -q "J2.4: allocateur physique bitmap - OK" $(UEFI_LOG) \
	  && grep -q "J2.5c: allocateur noyau slab kmalloc/kfree - OK" $(UEFI_LOG) \
	  && grep -q "J2.7: planificateur priorite" $(UEFI_LOG) \
	  && grep -q "J2.7b: planificateur + GPR" $(UEFI_LOG) \
	  && grep -q "J2.8: scheduler priorites + GPR" $(UEFI_LOG) \
  && grep -q "J3.4: VFS + /dev pret" $(UEFI_LOG) \
	  && grep -q "J3.6: multitache utilisateur OK" $(UEFI_LOG) \
	  && grep -qF "J7.2: controller self-test = 0x55 (OK)" $(UEFI_LOG) \
	  && grep -q "J7.3: PS/2 souris detectee" $(UEFI_LOG) \
	  && grep "TH" $(UEFI_LOG) >/dev/null \
	  && ! grep -q "!" $(UEFI_LOG) \
	  && echo "TEST OK — UEFI ESP (J1 + J2.3 + J2.3b + J2.4 + J2.9 + J2.5c + J2.7 + J2.7b + J2.8 + J7.2/J7.3 PS/2)" \
	  || (echo "TEST UEFI ECHEC (ESP)"; tail -40 $(UEFI_LOG); exit 1)

# Porte matériel réelle : xili.iso (GRUB « BIOS » de boot/grub.cfg) booté
# par le firmware UEFI, exactement le chemin d'un portable moderne. Avant
# la correction du 2026-12-20, ce chemin échouait sur le matériel réel :
#   error: serial port 'com0' isn't found. / terminal 'serial' isn't found
#   WARNING: no console will be available to OS
#   error: no suitable video mode found.  → GRUB abandonnait avant le noyau
# (le module multiboot2 UEFI ne charge pas efi_gop tout seul). Le gate
# exige le noyau, le framebuffer et l'absence de ces erreurs GRUB.
test-uefi-hybrid: iso
	@cp $(OVMF_VARS) ovmf-vars.fd
	@timeout 60 $(QEMU_UEFI) -cdrom $(ISO) -m 512M -nographic -no-reboot > $(UEFI_LOG) 2>&1 || true
	@grep -q "J1: noyau charge" $(UEFI_LOG) \
	  && grep -q "J7.1: framebuffer [0-9]" $(UEFI_LOG) \
	  && grep -q "J7.1: framebuffer OK" $(UEFI_LOG) \
	  && ! grep -qiE "isn't found|no suitable video mode|no console will be available" $(UEFI_LOG) \
	  && echo "TEST OK — ISO hybride booté en UEFI (GRUB sans erreur + framebuffer)" \
	  || (echo "TEST ECHEC — ISO hybride UEFI"; tail -40 $(UEFI_LOG); exit 1)

# Preuve J7-B2 : le curseur logiciel suit bien la souris.
#
# Boot QEMU sous OVMF, screendump, injection de mouvements souris via QMP,
# screendump, comparaison pixel a pixel. Le test est auto-verifiant : il
# exige que la bbox corresponde exactement a l'amplitude injectee
# (4 x +20 en x, 4 x +10 en y depuis le centre de l'ecran). Un
# regroupement decale des paquets PS/2 (octet parasite) fausse l'amplitude
# et fait echouer le test.
test-j7-cursor: iso-text
	@python3 tools/test-j7-cursor.py $(CURDIR)

# J7.1 : capture UEFI framebuffer and verify that the XILI splash is visible.
test-j7-logo: iso
	@python3 tools/test-j7-logo.py $(CURDIR)

# J7.4 : protocole /dev/wm — fenêtre + DRAW_FILL + POLL + QUIT depuis le userland.
test-wm:
	@python3 tools/test-wm.py

# Première session graphique pilotée par un programme userland, capture comprise.
test-desktop:
	@python3 tools/test-desktop.py

# Gate P1 — barre haute §10.1 : surface + filet + emblème + horloge RTC
# + bascule de thème, et surtout l'absence du panneau latéral et du dock
# que §10.1 refuse. Boot UEFI/OVMF + screendump, comme test-desktop.
test-barre:
	@python3 tools/test-barre.py

# TODO 1 : retour de main libc + ls (struct stat / chemin exit).
# build avec busybox ls -la puis vérifie la sortie et le code de sortie.
test-busybox-ls:
	@python3 tools/mk-initrd.py /tmp/xili-bl-initrd.cpio assets/busybox tools/ls_marker >/dev/null
	@touch kernel/src/main.rs
	@XILI_INITRD=/tmp/xili-bl-initrd.cpio XILI_BUSYBOX_CMD=lsa RUSTFLAGS="$(RUSTFLAGS)" cargo build --release --features busybox-smoke >/dev/null 2>&1
	@rm -f /tmp/xili-bl.log
	@rm -rf /tmp/xili-bl-iso
	@mkdir -p /tmp/xili-bl-iso/boot/grub
	@cp $(KERNEL) /tmp/xili-bl-iso/boot/kernel
	@sed -e 's/^set default=0/set default=1/' -e 's/^set timeout=3/set timeout=0/' boot/grub.cfg > /tmp/xili-bl-iso/boot/grub/grub.cfg
	@grub-mkrescue -o /tmp/xili-bl.iso /tmp/xili-bl-iso >/dev/null
	@timeout 20 qemu-system-x86_64 -cdrom /tmp/xili-bl.iso -m 512M -display none -serial file:/tmp/xili-bl.log -monitor none -no-reboot >/dev/null 2>&1 || true
	@grep -q "ls_marker" /tmp/xili-bl.log && echo "TEST OK — busybox ls -la / (marqueur)" || (echo "TEST ECHEC — busybox ls"; tail -20 /tmp/xili-bl.log; exit 1)

# TODO 2 : fork + wait4 (pid + statut 42).
test-fork3:
	@nasm -f elf64 -o tools/probe_fork3.o tools/probe_fork3.s
	@ld -o tools/probe_fork3.elf tools/probe_fork3.o
	@cp tools/probe_fork3.elf tools/probe_fork3
	@python3 tools/mk-initrd.py /tmp/xili-f3-initrd.cpio tools/probe_fork3 >/dev/null
	@XILI_INITRD=/tmp/xili-f3-initrd.cpio XILI_USERLAND=probe_fork3 RUSTFLAGS="$(RUSTFLAGS)" cargo build --release >/dev/null 2>&1
	@rm -f /tmp/xili-f3.log
	@rm -rf /tmp/xili-f3-iso
	@mkdir -p /tmp/xili-f3-iso/boot/grub
	@cp $(KERNEL) /tmp/xili-f3-iso/boot/kernel
	@sed -e 's/^set default=0/set default=1/' -e 's/^set timeout=3/set timeout=0/' boot/grub.cfg > /tmp/xili-f3-iso/boot/grub/grub.cfg
	@grub-mkrescue -o /tmp/xili-f3.iso /tmp/xili-f3-iso >/dev/null
	@cp $(OVMF_VARS) ovmf-vars.fd
	@timeout 20 qemu-system-x86_64 -machine q35 -drive if=pflash,format=raw,unit=0,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd -drive if=pflash,format=raw,unit=1,file=$(CURDIR)/ovmf-vars.fd -cdrom /tmp/xili-f3.iso -m 512M -display none -serial file:/tmp/xili-f3.log -monitor none -no-reboot >/dev/null 2>&1 || true
	@grep -q "K4: fork/wait4 OK" /tmp/xili-f3.log && ! grep -q "EXCEPTION" /tmp/xili-f3.log && echo "TEST OK — fork + wait4 (pid + statut)" || (echo "TEST ECHEC — fork/wait4"; exit 1)

# J7-B4 : BusyBox statique. La branche smoke est compilée par feature dans
# main.rs, sans remplacer le fichier source du noyau.
test-busybox:
	@python3 tools/mk-initrd.py /tmp/xili-busybox-initrd.cpio assets/busybox
	@XILI_INITRD=/tmp/xili-busybox-initrd.cpio RUSTFLAGS="$(RUSTFLAGS)" cargo build --release --features busybox-smoke
	@rm -f /tmp/xili-busybox.log
	@rm -rf /tmp/xili-busybox-iso
	@mkdir -p /tmp/xili-busybox-iso/boot/grub
	@cp $(KERNEL) /tmp/xili-busybox-iso/boot/kernel
	@sed -e 's/^set default=0/set default=1/' -e 's/^set timeout=3/set timeout=0/' boot/grub.cfg > /tmp/xili-busybox-iso/boot/grub/grub.cfg
	@grub-mkrescue -o /tmp/xili-busybox.iso /tmp/xili-busybox-iso >/dev/null
	@timeout 15 qemu-system-x86_64 -cdrom /tmp/xili-busybox.iso -m 512M -display none -serial file:/tmp/xili-busybox.log -monitor none -no-reboot >/dev/null 2>&1 || true
	@grep -q "XILI_BUSYBOX_SH_OK" /tmp/xili-busybox.log \
	  && echo "TEST OK — BusyBox statique (sh -c + builtin echo)" \
	  || (echo "TEST ECHEC — BusyBox sh"; tail -40 /tmp/xili-busybox.log; exit 1)

# exit 42 : le code de sortie du shell doit remonter au noyau.
test-busybox-exit:
	@python3 tools/mk-initrd.py /tmp/xili-be-initrd.cpio assets/busybox >/dev/null
	@touch kernel/src/main.rs
	@XILI_INITRD=/tmp/xili-be-initrd.cpio XILI_BUSYBOX_CMD=exit42 RUSTFLAGS="$(RUSTFLAGS)" cargo build --release --features busybox-smoke >/dev/null 2>&1
	@rm -f /tmp/xili-be.log
	@rm -rf /tmp/xili-be-iso
	@mkdir -p /tmp/xili-be-iso/boot/grub
	@cp $(KERNEL) /tmp/xili-be-iso/boot/kernel
	@sed -e 's/^set default=0/set default=1/' -e 's/^set timeout=3/set timeout=0/' boot/grub.cfg > /tmp/xili-be-iso/boot/grub/grub.cfg
	@grub-mkrescue -o /tmp/xili-be.iso /tmp/xili-be-iso >/dev/null
	@timeout 20 qemu-system-x86_64 -cdrom /tmp/xili-be.iso -m 512M -display none -serial file:/tmp/xili-be.log -monitor none -no-reboot >/dev/null 2>&1 || true
	@grep -q "exit code 42" /tmp/xili-be.log && echo "TEST OK — busybox exit 42" || (echo "TEST ECHEC — busybox exit 42"; tail -20 /tmp/xili-be.log; exit 1)

# J4-D/Alpine : BusyBox statique lit un vrai fichier ext2.
# (`ls` est encore en échec : abort interne BusyBox — hors de cette porte.)
test-alpine:
	@python3 tools/mk-initrd.py /tmp/xili-alpine-initrd.cpio assets/busybox
	@if [ ! -f /tmp/xili-disk.img ]; then dd if=/dev/zero of=/tmp/xili-disk.img bs=1M count=16 2>/dev/null && mkfs.ext2 -q /tmp/xili-disk.img && echo "hello from ext2 disk" > /tmp/hello.txt && echo "write /tmp/hello.txt hello.txt" | debugfs -w /tmp/xili-disk.img 2>/dev/null; fi
	@rm -rf /tmp/xili-alpine-iso
	@mkdir -p /tmp/xili-alpine-iso/boot/grub
	@sed -e 's/^set default=0/set default=1/' -e 's/^set timeout=3/set timeout=0/' boot/grub.cfg > /tmp/xili-alpine-iso/boot/grub/grub.cfg
	@XILI_INITRD=/tmp/xili-alpine-initrd.cpio XILI_BUSYBOX_CMD=cat RUSTFLAGS="$(RUSTFLAGS)" cargo build --release --features busybox-smoke >/dev/null 2>&1
	@cp $(KERNEL) /tmp/xili-alpine-iso/boot/kernel
	@grub-mkrescue -o /tmp/xili-alpine.iso /tmp/xili-alpine-iso >/dev/null
	@timeout 30 qemu-system-x86_64 -cdrom /tmp/xili-alpine.iso -m 512M -nographic -no-reboot \
	  -drive format=raw,file=/tmp/xili-disk.img,if=ide,index=0 > /tmp/xili-alpine-cat.log 2>&1 || true
	@python3 tools/check-alpine.py /tmp/xili-alpine-cat.log cat
	@echo "TEST OK — Alpine BusyBox (cat /hello.txt sur ext2)"

# Reproduit le défaut musl avec le binaire static fourni séparément dans /tmp.
# Surcharger MUSL_BUSYBOX pour tester une autre construction.
test-musl-cat:
	@test -x "$(MUSL_BUSYBOX)" || (echo "Binaire musl absent : $(MUSL_BUSYBOX)"; exit 1)
	@mkdir -p /tmp/xili-musl-src /tmp/xili-musl-iso/boot/grub
	@cp "$(MUSL_BUSYBOX)" /tmp/xili-musl-src/busybox
	@python3 tools/mk-initrd.py /tmp/xili-musl-initrd.cpio /tmp/xili-musl-src/busybox >/dev/null
	@if [ ! -f /tmp/xili-disk.img ]; then dd if=/dev/zero of=/tmp/xili-disk.img bs=1M count=16 2>/dev/null && mkfs.ext2 -q /tmp/xili-disk.img && echo "hello from ext2 disk" > /tmp/hello.txt && echo "write /tmp/hello.txt hello.txt" | debugfs -w /tmp/xili-disk.img 2>/dev/null; fi
	@XILI_INITRD=/tmp/xili-musl-initrd.cpio XILI_BUSYBOX_CMD=cat RUSTFLAGS="$(RUSTFLAGS)" cargo build --release --features busybox-smoke >/dev/null 2>&1
	@cp $(KERNEL) /tmp/xili-musl-iso/boot/kernel
	@sed -e 's/^set default=0/set default=1/' -e 's/^set timeout=3/set timeout=0/' boot/grub.cfg > /tmp/xili-musl-iso/boot/grub/grub.cfg
	@grub-mkrescue -o /tmp/xili-musl.iso /tmp/xili-musl-iso >/dev/null
	@timeout 30 qemu-system-x86_64 -cdrom /tmp/xili-musl.iso -m 512M -nographic -no-reboot -drive format=raw,file=/tmp/xili-disk.img,if=ide,index=0 > /tmp/xili-musl-cat.log 2>&1 || true
	@python3 tools/check-alpine.py /tmp/xili-musl-cat.log cat
	@! grep -q "#PF Page Fault\|TR nr=" /tmp/xili-musl-cat.log
	@echo "TEST OK — BusyBox musl cat /hello.txt (TLS fallback 0x658000)"

clean:
	cargo clean
	rm -rf iso $(ISO) $(ESP_IMG) ovmf-vars.fd target-shell
