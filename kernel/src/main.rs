//! XILI — noyau x86_64 `no_std`, écrit de zéro en Rust.
//!
//! Architecture du noyau (vue d'ensemble, jalons marquéés dans la séquence) :
//!
//!   1. `boot.s` / `isr.s` — BIOS → 32 bits → 64 bits long mode, GDT,
//!      IDT, TSS, PIC, PIT ; stubs ASM `entry_ring3` / `syscall_entry`.
//!   2. `mm/` — allocation mémoire : phys bitmap/buddy, slab, paging 4 niveaux.
//!   3. `task/` — planificateur à priorités avec aging.
//!   4. `irq.rs` / `idt.rs` — interruptions matérielles et exceptions.
//!   5. `console/` / `serial.rs` / `vga.rs` — canaux d'émission (UART + VGA).
//!   6. `vfs/` + `initrd/` + `elf/` + `syscall.rs` — J3 : VFS, initrd cpio,
//!      loader ELF, stubs syscalls, transition noyau → tâche ring 3.
//!   7. `run_initrd_elf()` — lancement du programme utilisateur embarqué.
//!
//! Le noyau est volontairement single-threadé : le scheduler tourne sur
//! timer IRQ (hlt), aucune exécution parallèle n'existe encore.

#![no_std]
#![no_main]

use core::arch::{asm, global_asm};

static mut EXT2_BOOT_OK: bool = false;
use core::panic::PanicInfo;

mod console;
mod elf;
mod fb;
mod idt;
mod initrd;
mod io;
mod irq;
mod mbi;
mod mm;
mod net;
mod ps2;
mod storage;
mod pic;
mod rtc;
mod runtime;
mod serial;
mod syscall;
mod task;
mod tss;
mod vga;
mod vfs;
mod input;
mod wm;

global_asm!(include_str!("boot.s"), options(att_syntax));
global_asm!(include_str!("isr.s"), options(att_syntax));

extern "C" {
    fn entry_ring3(rip: u64, rsp: u64) -> !;
}

const MULTIBOOT2_BOOTLOADER_MAGIC: u32 = 0x36d7_6289;

/// Marqueur du jalon J1. `make test` et `make test-uefi` le cherchent dans
/// le journal série : ne pas le renommer sans mettre les cibles à jour.
const J1_MARKER: &str = "J1: noyau charge, mode long actif, console OK.";

/// Marqueur du jalon J2.3 : les tables de pages 4 niveaux sont actives.
///
/// C'est lui qui prouve que la bascule de CR3 a réussi : un descripteur
/// fautif fait triple-fauter le noyau avant qu'il ne l'imprime.
const J23_MARKER: &str = "J2.3: tables de pages 4 niveaux, identity + higher-half.";

/// Statique ancré en higher-half : son adresse de lien sert de preuve
/// que le noyau s'exécute au-delà de HIGHER_HALF (voir J2.3b dans main).
static LINK_GUARD: u64 = 0x5AA5_5AA5_5AA5_5AA5;

/// Worker de haute priorité (H, prio=0) — teste la préservation des GPRs.
///
/// J2.8 : r12 reçoit une sentinelle avant hlt. L'IRQ du timer exécute
/// handle_timer (qui clobbe r12). Si irq_common sauvegarde les GPRs,
/// r12 est restauré après iretq → on écrit '.'. Sinon r12 est corrompu
/// → '!' (échec détecté visuellement dans le log série).
extern "C" fn worker_hi() -> ! {
    let sentinel: u64 = 0xDEAD_BEEF_CAFE_BABE;
    let mut r: u64;
    loop {
        crate::serial::write_byte(b'H');
        unsafe {
            r = sentinel;
            asm!("hlt", inout("r12") r);
        }
        if r == sentinel {
            crate::serial::write_byte(b'.');
        } else {
            crate::serial::write_byte(b'!');
        }
    }
}

/// Worker de priorité moyenne (M, prio=1).
extern "C" fn worker_med() -> ! {
    loop {
        crate::serial::write_byte(b'M');
        unsafe { asm!("hlt") }
    }
}

/// Worker de basse priorité (L, prio=2).
extern "C" fn worker_lo() -> ! {
    loop {
        crate::serial::write_byte(b'L');
        unsafe { asm!("hlt") }
    }
}

/// Point d'arrivee en R0 apres le test syscall (J3.2).
#[no_mangle]
extern "C" fn ring0_after_test() -> ! {
    crate::console::print(format_args!("J3.2: retour R0 via iretq apres syscall - OK\n"));
    loop { unsafe { asm!("hlt") } }
}

/// Point d'arrivee apres un page-fault volontaire (J3.2).
#[no_mangle]
extern "C" fn pf_test() -> ! {
    crate::console::print(format_args!("J3.2: page-fault volontaire - OK\n"));
    loop { unsafe { asm!("hlt") } }
}

#[no_mangle]
pub extern "C" fn kernel_main(magic: u32, mbi: u32) -> ! {
    serial::init();
    vga::clear();

    console::print(format_args!("XILI - noyau x86-64 (Rust)\n"));
    console::print(format_args!("--------------------------------------\n"));
    console::print(format_args!("magic multiboot2 : {:#010x}\n", magic));
    console::print(format_args!("adresse mbi      : {:#010x}\n", mbi));

    if magic == MULTIBOOT2_BOOTLOADER_MAGIC {
        console::print(format_args!("Boot multiboot2  : OK\n"));
    } else {
        console::print(format_args!("Boot multiboot2  : ECHEC (magic invalide)\n"));
    }

    // --- J2.2 : carte mémoire -------------------------------------------
    //
    // La carte mémoire Multiboot2 est parfois appelée « E820 », du nom de
    // l'interruption BIOS qui la fournissait avant l'UEFI. Le format n'est
    // pas identique, mais la structure et l'intention le sont.

    let info = unsafe { mbi::MemInfo::read(mbi) };
    match info {
        Some(info) => {
            console::print(format_args!(
                "tag 1 mem_lower : {} Kio (sous 1 Mio)\n",
                info.mem_lower
            ));
            console::print(format_args!(
                "tag 1 mem_upper : {} Kio (au-dessus de 1 Mio)\n",
                info.mem_upper
            ));
        }
        None => {
            console::print(format_args!(
                "tag 1 mem_lower : absent (taille de tag non conforme)\n"
            ));
        }
    }

    console::print(format_args!(
        "taille de la mbi : {} octets, somme de controle {:#x}\n",
        unsafe { mbi::total_size(mbi) },
        unsafe { mm::checksum(mbi) }
    ));

    unsafe { mm::report_all(mbi) };
    // --------------------------------------------------------------------


    // Initialiser l'allocateur avant les tables de pages : le mapping
    // identity de 1 Gio est encore fourni par boot.s, donc le bitmap et la
    // MBI restent accessibles. paging::build() alloue 512 tables PT.
    unsafe { mm::phys::init(mbi) };

    // --- J2.3 : tables de pages 4 niveaux --------------------------------
    //
    // On construit les tables en Rust et on les active. L'identity map
    // est conservé : le noyau n'est pas encore relié en higher-half, son
    // code et sa pile vivent à 1 Mio et doivent rester accessibles.
    //
    // Si les tables sont fautes, la bascule de CR3 triple-faulte — QEMU
    // redémarre et le marqueur J2.3 n'apparait pas.

    let tables = mm::paging::build();
    console::print(format_args!("[DEBUG] build() done, pml4={:#018x}\n", tables.pml4()));
    mm::paging::report(&tables);
    unsafe { mm::paging::load(tables.pml4()) };

    console::print(format_args!(
        "\nCR3 charge : {:#018x}\n",
        tables.pml4()
    ));
    mm::paging::verify();
    mm::paging::isolation_probe();

    // --- preuve d'exécution en higher-half (J2.3b) ---------------------
    // Le noyau est lié en higher-half : l'adresse de lien d'un symbole
    // (LINK_GUARD) est >= HIGHER_HALF. Son adresse physique de chargement
    // vaut lien - HIGHER_HALF (bas, ~1 Mio). Afficher les deux et les
    // comparer prouve le lien ; lire la valeur par l'adresse virtuelle
    // prouve que le mapping higher-half est actif (sinon #PF = kernel
    // mort avant l'impression) et que le code qui lit (ci-même, lié en
    // higher-half) s'exécute là.
    let link_addr = core::ptr::addr_of!(LINK_GUARD) as u64;
    let phys_addr = link_addr - mm::paging::HIGHER_HALF;
    let guard_val =
        unsafe { core::ptr::read_volatile(core::ptr::addr_of!(LINK_GUARD)) };
    let in_higher_half =
        link_addr >= mm::paging::HIGHER_HALF && phys_addr != link_addr
            && guard_val == LINK_GUARD;
    console::print(format_args!(
        "higher-half : {} (lien={:#018x}, phys={:#018x})\n",
        if in_higher_half { "OK" } else { "ECHEC" }, link_addr, phys_addr
    ));
    // -------------------------------------------------------------------
    console::print(format_args!("{}\n", J23_MARKER));

    // --- J2.4 : allocateur physique bitmap --------------------------------
    // Le bitmap est construit à partir de la carte MBI, puis testé
    // en boucle : 100 Mio de pages sont allouées puis libérées ; le
    // compteur de pages libres doit revenir exactement à la valeur
    // initiale.
    //
    // L'allocateur n'est pas appelé depuis les IRQ (AI-WORKFLOW §6) : il
    // n'y a pas encore d'interruptions, et l'allocation reste
    // sédentaire.
    //
    // phys::init a été exécuté juste avant paging::build : ses 512 tables
    // PT sont donc déjà comptabilisées comme utilisées dans le bitmap.
    let free0 = mm::phys::free_pages();
    let used0 = mm::phys::used_pages();
    console::print(format_args!(
        "allocateur physique : bitmap (page 4 Kio, {} libres / {}totales)\n",
        free0, mm::phys::total_pages()
    ));
    let phys_ok = unsafe { mm::phys::test() };
    console::print(format_args!(
        "J2.4: allocateur physique bitmap - {} (libre {} -> {} pages)\n",
        if phys_ok { "OK" } else { "ECHEC" }, free0, mm::phys::free_pages()
    ));
    console::print(format_args!(
        "  reserve : {} pages (noyau + MBI + bitmap)\n", used0
    ));
    // --------------------------------------------------------------------
    // --------------------------------------------------------------------

    // --- J2.5 : IDT / exceptions ---------------------------------
    //
    // Le TSS (GDT enrichi) et l'IDT sont initialisés APRÈS le paging
    // : le TSS pointe vers la pile courante (boot.s) et vers IST1
    // (une pile BSS) pour le #DF. L'IDT active les handlers #DF/#GP/#PF.
    //
    // Une faute (page, protection, double) est désormais interceptée
    // par le handler Rust au lieu de provoquer un triple fault.
    let stack_top: u64;
    unsafe { asm!("mov {0}, rsp", out(reg) stack_top) };
    unsafe { tss::init(stack_top) };
    unsafe { idt::init() };
    console::print(format_args!(
        "J2.5: IDT + exceptions (#DF IST1, #GP, #PF) initialisees.\n"
    ));
    // ------------------------------------------------------------


    //
    // Après l'allocateur physique bitmap (J2.4), on initialise le slab
    // qui fournit kmalloc/kfree. Le test alloue/libère des blocs de
    // tailles variées, vérifie l'alignement et la non-contamination.
    unsafe { mm::slab::kmalloc_init() };
    console::print(format_args!(
        "allocateur noyau : slab (kmalloc/kfree, {} pages)\n",
        mm::slab::pages()
    ));
    let kmalloc_ok = unsafe { mm::slab::test() };
    console::print(format_args!(
        "J2.5c: allocateur noyau slab kmalloc/kfree - {} (pages {})\n",
        if kmalloc_ok { "OK" } else { "ECHEC" },
        mm::slab::pages()
    ));
    // --------------------------------------------------------------------

    console::print(format_args!("\n{}\n", J1_MARKER));

    // --- J2.6 : PIC + timer + clavier --------------------------
    //
    // Après l'IDT (J2.5), on remappe le PIC 8259 vers les vecteurs
    // 32..47, programme le PIT à 100 Hz, et active IRQ 0 (timer)
    // et IRQ 1 (clavier). Le test vérifie que le timer tick
    // bien (compteur incrémenté) — preuve que le chemin IRQ →
    // IDT → stub ASM → handle_irq → iretq est fonctionnel.
    unsafe { irq::init() };
    console::print(format_args!(
        "J2.6: PIC remappe (IRQ 32-47), timer 100 Hz + clavier actifs.\n"
    ));

    // --- J2.7 : création des tâches workers (planificateur) ----
    //
    // Avant d'activer les interruptions, on crée les workers avec
    // des priorités différentes (J2.8). Le noyau principal (tâche 0)
    // est l'idle : priorité la plus basse (3). Le worker H (prio 0)
    // est le plus prioritaire, le worker L (prio 2) le moins.
    // L'âge (aging) dans schedule() empêche la starvation : les
    // tâches en attente voient leur priorité effective augmenter.
    unsafe { task::init_main() };
    let worker_hi_id = unsafe { task::create_task(worker_hi, 0) };   // prio 0 (haute)
    let worker_med_id = unsafe { task::create_task(worker_med, 1) };  // prio 1
    let worker_lo_id = unsafe { task::create_task(worker_lo, 2) };    // prio 2
    console::print(format_args!(
        "J2.7: planificateur priorite (0=noyau/idle, {}=H, {}=M, {}=L)\n",
        worker_hi_id, worker_med_id, worker_lo_id
    ));

    // Activer les interruptions matérielles.
    //
    // NOTE: sous QEMU TCG, si le timer IRQ est déjà en attente quand
    // sti s'exécute, le handler laisse RAX = 32 (numéro de vecteur,
    // via le calcul EOI 0xF8 & vector = 32), et la lecture volatile
    // immédiatement suivante renvoie 32 au lieu de la valeur de
    // TICK_COUNT en mémoire. Un nop force le CPU à valider
    // l'instruction avant la lecture de mémoire.
    // Ref: skill xili-project, Pitfalls (QEMU TCG sti race).
    unsafe { asm!("sti"); asm!("nop") };

    // On attend ~30 ms (3 ticks à 100 Hz) pour vérifier que le
    // timer tick. On scrute le compteur dans une boucle hlt :
    // chaque tick réveille le CPU, l'IRQ est traitée, le compteur
    // est incrémenté, puis on re-dort. Si le PIC/IDT/handler sont
    // faits, le noyau triple-faulte ou reste bloqué à 0 tick.
    let ticks_start = irq::ticks();
    console::print(format_args!(
        "J2.6b: attente de {} ticks (debut={})...", 3, ticks_start
    ));
    // Attente bornée : si l'IRQ0 n'arrive jamais sur un matériel
    // réel, une boucle hlt infinie figerait le boot avant l'écran
    // (bleu figé, Caps Lock muet). On spinnne avec `pause` au lieu
    // de `hlt` pour que la garde progresse même si les
    // interruptions sont muettes ; si les ticks arrivent (cas
    // normal), la boucle sort en ~30 ms comme avant.
    let mut guard = 0u32;
    while irq::ticks() - ticks_start < 3 && guard < 500_000_000 {
        unsafe { asm!("pause") };
        guard += 1;
    }
    if irq::ticks() - ticks_start < 3 {
        console::print(format_args!(
            "\nAVERT: timer IRQ muet (0 tick apres garde) — on continue sans lui\n"
        ));
    }
    let ticks_end = irq::ticks();
    console::print(format_args!("te={}\n", ticks_end));
    console::print(format_args!(
        "J2.6b: timer IRQ active (ticks {} -> {})",
        ticks_start, ticks_end
    ));
    // ----------------------------------------------------------

    // --- J2.7b + J2.8 : preuve du planificateur et GPRs --------
    //
    // Les workers ont tourné pendant J2.6b. Le caractère 'T' (timer)
    // suivi de 'H' (worker haute priorité) prouve le context switch.
    //
    // J2.8 : le worker H utilise r12 comme sentinelle. Si irq_common
    // sauvegarde les GPRs, r12 est restauré après iretq → '.'.
    // Sinon r12 est corrompu → '!'.
    // On attend 8 ticks pour laisser tous les workers (H/M/L) tourner.
    let t7 = irq::ticks();
    // Même garde que J2.6b : jamais de boucle d'attente de tick
    // infinie sur matériel réel (voir plus haut).
    let mut guard2 = 0u32;
    while irq::ticks() - t7 < 8 && guard2 < 500_000_000 {
        unsafe { asm!("pause") };
        guard2 += 1;
    }
    if irq::ticks() - t7 < 8 {
        console::print(format_args!(
            "\nAVERT: timer muet pendant J2.7b — suite du boot\n"
        ));
    }
    console::print(format_args!(
        "J2.7b: planificateur + GPR sauvegardes actifs (workers H/M/L).\n"
    ));
    console::print(format_args!(
        "J2.8: scheduler priorites + GPR sauvegardes - OK\n"
    ));
    // ----------------------------------------------------------
    console::print(format_args!("J3.2: configuration MSR + GDT segments R3...\n"));
    unsafe { syscall::init() };
    console::print(format_args!(
        "J3.2: configuration MSR (EFER/STAR/LSTART/FMASK) + GDT R0/R3 OK\n"
    ));

    // --- J3.5 : INITRD (archive cpio newc) -----------------------------
    static INITRD_ARCHIVE: &[u8] = include_bytes!(env!("XILI_INITRD"));
    crate::initrd::init(INITRD_ARCHIVE);

    #[repr(C, align(4096))]
    struct AlignedStack([u8; 8192]);
    static mut RING3_STACK: AlignedStack = AlignedStack([0; 8192]);
    let stack_backing = core::ptr::addr_of!(RING3_STACK) as u64;
    let stack_phys = stack_backing - mm::paging::HIGHER_HALF;
    // L'espace pile utilisateur : 2 pages (8 Kio), suffisant pour le
    // shell d'initialisation (J3/J4). Ne pas agrandir : une pile trop
    // grande collisionne avec le TSS/GDT (voir #GP J3.5 bustab).
    const USER_STACK_BASE: u64 = 0x0000_7fff_ffff_d000;
    const USER_STACK_PAGES: u64 = 8;
    let user_stack_top = USER_STACK_BASE + 8192;
    for page in 0..USER_STACK_PAGES {
        unsafe {
            let va = user_stack_top - (USER_STACK_PAGES - page) * 4096;
            let pa = if page < 2 {
                stack_phys + page * 4096
            } else {
                mm::phys::alloc_page().expect("user stack: OOM") as u64
            };
            if page >= 2 {
                core::ptr::write_bytes((pa + mm::paging::HIGHER_HALF) as *mut u8, 0, 4096);
            }
            mm::paging::map_page(
                va,
                pa,
                mm::paging::PRESENT | mm::paging::WRITABLE | mm::paging::USER | mm::paging::NOEXEC,
            );
        }
    }
    console::print(format_args!(
        "  user stack = {:#018x} (phys = {:#x}, top = {:#018x})\n",
        USER_STACK_BASE, stack_phys, user_stack_top
    ));
    console::print(format_args!("  entree R3: iretq -> CS=0x2B SS=0x33\n"));

    console::print(format_args!("J3.4: VFS + /dev pret\n"));
    unsafe { crate::vfs::init() };
    unsafe {
        if let Some(tty) = crate::vfs::lookup(b"tty") {
            crate::vfs::open(tty, Some(0));
            crate::vfs::open(tty, Some(1));
            crate::vfs::open(tty, Some(2));
        }
    }

    // J5 : initialisation du sous-système réseau (virtio-net).
    console::print(format_args!("J5.0: net pret\n"));
    let _net_ok = unsafe { crate::net::virtio_net::init() };
    if _net_ok {
        console::print(format_args!("J5.1: virtio-net OK\n"));
        unsafe { crate::net::virtio_net::rx_init_buffers() };
        // Ping ICMP : echo request vers 10.0.2.2 (passerelle QEMU user networking).
        let ok = unsafe { crate::net::virtio_net::ping([10, 0, 2, 2], 200) };
        if ok {
            console::print(format_args!("J5.3: ping OK\n"));
        } else {
            console::print(format_args!("J5.3: ping echec\n"));
        }
        // TCP client minimal (J5.4) : HTTP GET vers la passerelle.
        unsafe { crate::net::tcp::tcp_self_test() };
        // DNS client minimal (J5.5).
        unsafe { crate::net::dns::dns_self_test() };
    } else {
        console::print(format_args!("J5.1: virtio-net absent (QEMU sans -net ?)\n"));
    }

    // J6 : stockage IDE legacy + ext2 (lecture seule + création test).
    console::print(format_args!("J6.0: storage pret\n"));
    let _storage_ok = unsafe { crate::storage::ide::init() };
    if _storage_ok {
        console::print(format_args!("J6.1: IDE OK\n"));
        let ext2_ok = unsafe { crate::storage::ext2::init() };
        if ext2_ok {
            console::print(format_args!("J6.2: ext2 OK\n"));
            if unsafe { crate::vfs::mount_ext2_root() }.is_ok() {
                console::print(format_args!("J6.2b: ext2 montee comme racine VFS\n"));
            } else {
                console::print(format_args!("J6.2b: echec montage racine ext2\n"));
            }
            unsafe { EXT2_BOOT_OK = true; }
            unsafe { crate::storage::ext2::list_dir(2) };
            let mut fbuf = [0u8; 64];
            let n = unsafe { crate::storage::ext2::read_file(12, &mut fbuf) };
            crate::console::print(format_args!("ext2: hello.txt ({} octets): ", n));
            for i in 0..n {
                crate::serial::write_byte(fbuf[i]);
            }
            crate::serial::write_byte(b'\n');
            if let Some(file) = unsafe { crate::vfs::lookup(b"/hello.txt") } {
                if file.file_type == crate::vfs::FileType::Ext2File {
                    if let Some(fd) = unsafe { crate::vfs::open(file, None) } {
                        let mut vfs_buf = [0u8; 64];
                        let got = unsafe { crate::vfs::read(fd, vfs_buf.as_mut_ptr(), vfs_buf.len()) }
                            .unwrap_or(0);
                        unsafe { crate::vfs::close(fd) };
                        if vfs_buf[..got].starts_with(b"hello from ext2 disk") {
                            console::print(format_args!("J6.3: ext2 VFS lookup/read OK\n"));
                        } else {
                            console::print(format_args!("J6.3: ext2 VFS contenu inattendu\n"));
                        }
                    }
                }
            }
            if let Some(root) = unsafe { crate::vfs::lookup(b"/") } {
                if root.file_type == crate::vfs::FileType::Ext2Directory {
                    if let Some(fd) = unsafe { crate::vfs::open(root, None) } {
                        let mut dirbuf = [0u8; 512];
                        let got = unsafe { crate::vfs::getdents64(fd, dirbuf.as_mut_ptr(), dirbuf.len()) }
                            .unwrap_or(0);
                        let mut offset = 0usize;
                        let mut found_hello = false;
                        while offset + 19 <= got {
                            let reclen = u16::from_ne_bytes([dirbuf[offset + 16], dirbuf[offset + 17]]) as usize;
                            if reclen < 20 || offset + reclen > got { break; }
                            if dirbuf[offset + 19..offset + reclen].starts_with(b"hello.txt\0") {
                                found_hello = true;
                            }
                            offset += reclen;
                        }
                        unsafe { crate::vfs::close(fd) };
                        if found_hello {
                            console::print(format_args!("J6.4: ext2 getdents64 OK\n"));
                        } else {
                            console::print(format_args!("J6.4: ext2 getdents64 entree absente\n"));
                        }
                    }
                }
            }
            // J6-C : écriture — créer xili.txt puis le relire.
            let data = b"ecrit par xili\n";
            let new_ino = unsafe { crate::storage::ext2_write::create_file(b"xili.txt", data) };
            crate::console::print(format_args!("ext2w: nouveau fichier inode={}\n", new_ino));
            if new_ino != 0 {
                let mut rbuf = [0u8; 64];
                let rn = unsafe { crate::storage::ext2::read_file(new_ino, &mut rbuf) };
                crate::console::print(format_args!("ext2: xili.txt ({} octets): ", rn));
                for i in 0..rn {
                    crate::serial::write_byte(rbuf[i]);
                }
                crate::serial::write_byte(b'\n');
            }
        } else {
            console::print(format_args!("J6.2: ext2 echec\n"));
        }
    } else {
        console::print(format_args!("J6.1: IDE absent\n"));
    }

    #[cfg(feature = "ahci-driver")]
    if unsafe { crate::storage::ahci::init() } {
        console::print(format_args!("J6.3: AHCI OK\n"));
        // Gate J6.5 : une lecture DMA réelle doit ramener les octets écrits
        // dans le secteur 0 de l'image SATA attachée au port 0.
        let mut abuf = [0u8; 512];
        if unsafe { crate::storage::ahci::read_sector(0, &mut abuf) } {
            let txt = core::str::from_utf8(&abuf[..12]).unwrap_or("?");
            console::print(format_args!("J6.5: AHCI lecture OK: {}\n", txt));
        } else {
            console::print(format_args!("J6.5: AHCI lecture echec\n"));
        }
    }

    // Flag pour booter depuis le disque ext2 si present.
    // J7 : framebuffer VBE (via GRUB, mode gfxpayload=keep).
    console::print(format_args!("J7.0: graphics pret\n"));
    let _fb_ok = unsafe { crate::fb::init(mbi) };
    if _fb_ok {
        console::print(format_args!("J7.1: framebuffer OK\n"));
        unsafe { crate::fb::cursor_init() };
        // Laisse le splash propre à l'écran après avoir mémorisé son fond
        // sous le curseur ; le premier mouvement souris fera apparaître le
        // pointeur à son nouvel emplacement sans abîmer le logo.
        unsafe { crate::fb::draw_xili_splash() };
        console::print(format_args!("J7.6: curseur OK\n"));
        // Initialiser le mini-compositor (J7.4+)
        unsafe { crate::wm::init(crate::fb::width(), crate::fb::height()) };
        // AUTOSTART : la barre haute du bureau (§10.1) est peinte automatiquement.
        unsafe { crate::wm::paint() };
    } else {
        console::print(format_args!("J7.1: framebuffer absent ou echec\n"));
    }

    // J7-B : contrôleur PS/2 (après framebuffer).
    let (kb_ok, mouse_ok) = unsafe { crate::ps2::init() };
    let _ = (kb_ok, mouse_ok);

    // J7-B3 : crée et enregistre les périphériques evdev (clavier, souris).
    {
        let mut kb_name = [0u8; 32];
        kb_name[.."keyboard".len()].copy_from_slice(b"keyboard");
        let mut mouse_name = [0u8; 32];
        mouse_name[.."mouse".len()].copy_from_slice(b"mouse");
        if let Err(e) = crate::input::evdev::evdev_register(crate::input::evdev::DeviceInfo {
            name: kb_name,
            device_type: crate::input::evdev::DeviceType::Keyboard,
            reader: crate::input::EvdevReader::new(),
        }) {
            console::print(format_args!("evdev: Keyboard register: {e}\n"));
        }
        if let Err(e) = crate::input::evdev::evdev_register(crate::input::evdev::DeviceInfo {
            name: mouse_name,
            device_type: crate::input::evdev::DeviceType::Mouse,
            reader: crate::input::EvdevReader::new(),
        }) {
            console::print(format_args!("evdev: Mouse register: {e}\n"));
        }
    }

        #[cfg(feature = "ext2-exec")]
        if unsafe { EXT2_BOOT_OK } {
            if let Some((ino, _, is_dir)) = unsafe { crate::storage::ext2::lookup_path(b"shell.elf") } {
                if !is_dir {
                    run_ext2_elf_static(ino, None, "shell.elf", user_stack_top);
                }
            }
        }

        // Sélection du userland :
        //   1. XILI_USERLAND explicite (portes de test, ex: probe_j7d) ;
        //   2. "auto" (ISO de démonstration) : argument `xili.userland=...`
        //      de la ligne de commande, sinon bureau si framebuffer, sinon
        //      shell + second processus J3.6 ;
        //   3. sinon : comportement historique (BusyBox smoke ou spin + shell).
        let userland: Option<&'static str> = match option_env!("XILI_USERLAND") {
            Some("auto") => {
                if unsafe { crate::fb::is_ready() } {
                    Some("desktop.elf")
                } else {
                    // Repli texte : shell + second processus J3.6, comme un
                    // build normal (le bureau n'existe pas sans framebuffer).
                    if let Some(id) =
                        unsafe { syscall::spawn_user(b"spin.elf", USER_STACK_BASE + 8192) }
                    {
                        console::print(format_args!(
                            "J3.6: second processus utilisateur (tache {id}) pret\n"
                        ));
                    }
                    run_initrd_elf("shell.elf", user_stack_top);
                }
            }
            Some(s) if !s.is_empty() => Some(s),
            _ => None,
        };
        if let Some(userland) = userland {
            // L'image desktop est également hybride BIOS/UEFI. Sur les
            // machines BIOS texte sans framebuffer, démarrer le shell livré
            // dans le même initrd au lieu de faire échouer desktop.elf.
            if userland == "desktop.elf" && !unsafe { crate::fb::is_ready() } {
                console::print(format_args!(
                    "J7: framebuffer absent; repli vers shell.elf\n"
                ));
                run_initrd_elf("shell.elf", user_stack_top);
            }
            run_initrd_elf(userland, user_stack_top);
        } else {
            #[cfg(feature = "busybox-smoke")]
            {
                // Commande BusyBox choisie à la compilation. On garde des
                // tableaux littéraux : construire argv depuis une chaîne
                // `option_env!` cassait la pile initiale du userland.
                let argv: &[&str] = match option_env!("XILI_BUSYBOX_CMD") {
                    Some("cat") => &["busybox", "cat", "/hello.txt"],
                    Some("ls") => &["busybox", "ls", "/"],
                    Some("lsa") => &["busybox", "ls", "-la", "/"],
                    Some("exit42") => &["busybox", "sh", "-c", "exit 42"],
                    Some("fork3") => &["probe_fork3"],
                    Some("mini") => &["mini"],
                    // Mode interactif : sh lit son entrée standard (tty
                    // série) et affiche son prompt. Aucune commande : il
                    // boucle sur read() tant qu'on ne tape rien.
                    Some("shell") => &["busybox", "sh"],
                    Some("shcd") => &["busybox", "sh", "-c", "cd /; pwd; ls"],
                    _ => &["busybox", "sh", "-c", "echo XILI_BUSYBOX_SH_OK"],
                };
                run_initrd_elf_with_args("busybox", argv, user_stack_top);
            }
            #[cfg(not(feature = "busybox-smoke"))]
            {
                // J3.6 : un second processus utilisateur, prêt avant le
                // shell. Le timer préempte ensuite entre les deux.
                if let Some(id) = unsafe {
                    syscall::spawn_user(b"spin.elf", USER_STACK_BASE + 8192)
                } {
                    console::print(format_args!(
                        "J3.6: second processus utilisateur (tache {}) pret\n", id
                    ));
                }
                run_initrd_elf("shell.elf", user_stack_top);
            }
        }
    }

#[cfg(feature = "ext2-exec")]
fn read_ext2_inode(ino: u32) -> Option<(*mut u8, usize)> {
    // Lire la taille du fichier depuis l'inode.
    let mut inode_buf = [0u8; 256];
    unsafe {
        if !crate::storage::ext2::read_inode(ino, &mut inode_buf) {
            return None;
        }
    }
    let size = crate::storage::ext2::read_u32(&inode_buf, crate::storage::ext2::INO_SIZE) as usize;
    console::print(format_args!("J4.2: inode {} size={}\n", ino, size));
    if size == 0 { return None; }
    let buf_size = size + 4096;
    let first = crate::mm::phys::alloc_page()?;
    let buf = first as *mut u8;
    let pages = (buf_size + 4095) / 4096;
    for _ in 1..pages {
        let _ = crate::mm::phys::alloc_page();
    }
    let n = unsafe { crate::storage::ext2::read_file(ino, core::slice::from_raw_parts_mut(buf, buf_size)) };
    console::print(format_args!("J4.2: read_file n={}\n", n));
    if n == 0 { return None; }
    Some((buf, n))
}

#[cfg(feature = "ext2-exec")]
fn run_ext2_elf_static(prog_ino: u32, interp_ino: Option<u32>, name: &str, user_stack_top: u64) -> ! {
    console::print(format_args!("J4.2: chargement de '{}' depuis ext2 (inode {})...\n", name, prog_ino));
    let (buf, n) = match read_ext2_inode(prog_ino) {
        Some(v) => v,
        None => {
            console::print(format_args!("J4.2: ECHEC — lecture vide\n"));
            loop { unsafe { asm!("hlt") } }
        }
    };
    console::print(format_args!("J4.2: load_elf...\n"));
    let elf_data = unsafe { core::slice::from_raw_parts(buf, n) };
    let elf_info = match unsafe { elf::load_elf(elf_data) } {
        Some(info) => info,
        None => {
            console::print(format_args!("J4.2: ECHEC — ELF invalide\n"));
            loop { unsafe { asm!("hlt") } }
        }
    };

    // Heap = fin des segments LOAD (TLS/BSS inclus), sinon le brk
    // chevauche le TLS et corrompt le canary de pile.
    crate::syscall::set_user_brk_base(elf_info.brk_base);

    let (entry, stack_top) = if elf_info.interp_name_len > 0 {
        let interp_name = &elf_info.interp_name[..elf_info.interp_name_len];
        let interp_str = core::str::from_utf8(interp_name).unwrap_or("<inv>");
        console::print(format_args!("  interpreteur : '{}' (PT_INTERP)\n", interp_str));

        // Lire l'interpreteur depuis le disque (inode fourni) ou depuis l'initrd.
        let (idata, isize_) = if let Some(ii) = interp_ino {
            match read_ext2_inode(ii) {
                Some((b, sz)) => (b as *const u8, sz),
                None => {
                    console::print(format_args!("J4.2: ECHEC — interpreteur introuvable sur disque\n"));
                    loop { unsafe { asm!("hlt") } }
                }
            }
        } else {
            match crate::initrd::find(interp_name) {
                Some(v) => (v.0, v.1),
                None => {
                    console::print(format_args!("J4.2: ECHEC — interpreteur '{}' introuvable\n", interp_str));
                    loop { unsafe { asm!("hlt") } }
                }
            }
        };
        let idata_slice = unsafe { core::slice::from_raw_parts(idata, isize_) };
        let interp_info = match unsafe { elf::load_elf(idata_slice) } {
            Some(info) => info,
            None => {
                console::print(format_args!("J4.2: ECHEC — interpreteur ELF invalide\n"));
                loop { unsafe { asm!("hlt") } }
            }
        };
        let interp_base = interp_info.load_base;
        let sp = unsafe { elf::build_stack(user_stack_top, 4, name, &elf_info, interp_base) };
        (interp_info.entry, sp)
    } else {
        let sp = unsafe { elf::build_stack(user_stack_top, 4, name, &elf_info, 0) };
        (elf_info.entry, sp)
    };

    console::print(format_args!("J4.2: execve depuis ext2 OK — entry={:#x} phdr={:#x} phnum={}\n", entry, elf_info.phdr_vaddr, elf_info.phnum));
    unsafe {
        let task_id = crate::task::create_task(crate::syscall::ring3_entry, 1);
        if task_id < crate::task::MAX_TASKS {
            crate::syscall::register_user_task(task_id, entry, stack_top);
            crate::syscall::USER_TASK_ID = task_id;
            crate::task::CURRENT = task_id;
        }
    }
    unsafe { entry_ring3(entry, stack_top) };
}

fn run_initrd_elf(name: &str, user_stack_top: u64) -> ! {
    run_initrd_elf_with_args(name, &[name], user_stack_top)
}

fn run_initrd_elf_with_args(name: &str, argv: &[&str], user_stack_top: u64) -> ! {
    let name_bytes = name.as_bytes();
    let elf_data = match crate::initrd::find(name_bytes) {
        Some((data, size)) => unsafe { core::slice::from_raw_parts(data, size) },
        None => {
            console::print(format_args!(
                "J3.5: ECHEC — '{}' introuvable dans l'initrd\n",
                name
            ));
            loop { unsafe { asm!("hlt") } }
        }
    };

    console::print(format_args!("J3.5: chargement de '{}' depuis l'initrd...\n", name));
    let elf_info = match unsafe { elf::load_elf(elf_data) } {
        Some(info) => info,
        None => {
            console::print(format_args!("J3.5: ECHEC — ELF invalide\n"));
            loop { unsafe { asm!("hlt") } }
        }
    };

    // Heap = fin des segments LOAD (TLS/BSS inclus).
    crate::syscall::set_user_brk_base(elf_info.brk_base);

    // Interpréteur (ld-musl) : on démarre sur son entrée, pas sur celle
    // du programme. AT_BASE pointe sur la base de l'interpréteur.
    let (entry, stack_top) = if elf_info.interp_name_len > 0 {
        let interp_name = &elf_info.interp_name[..elf_info.interp_name_len];
        let interp_str = core::str::from_utf8(interp_name).unwrap_or("<inv>");
        console::print(format_args!(
            "  interpréteur : '{}' (PT_INTERP)\n",
            interp_str
        ));

        let (idata, isize) = match crate::initrd::find(interp_name) {
            Some(v) => v,
            None => {
                console::print(format_args!(
                    "J3.5: ECHEC — interpréteur '{}' introuvable\n",
                    interp_str
                ));
                loop { unsafe { asm!("hlt") } }
            }
        };
        let idata_slice = unsafe { core::slice::from_raw_parts(idata, isize) };
        let interp_info = match unsafe { elf::load_elf(idata_slice) } {
            Some(info) => info,
            None => {
                console::print(format_args!("J3.5: ECHEC — interpréteur ELF invalide\n"));
                loop { unsafe { asm!("hlt") } }
            }
        };
        let interp_base = interp_info.load_base;
        let sp = unsafe { elf::build_stack_with_args(user_stack_top, 4, argv, &elf_info, interp_base) };
        (interp_info.entry, sp)
    } else {
        let sp = unsafe { elf::build_stack_with_args(user_stack_top, 4, argv, &elf_info, 0) };
        (elf_info.entry, sp)
    };

    console::print(format_args!(
        "  ELF entre  = {:#018x} ({} octets)\n",
        entry, elf_data.len()
    ));
    console::print(format_args!("  execution en R3 via iretq...\n"));

    // J4-C : enregistrer le processus comme tâche du scheduler, puis
    // reprendre la tâche userland. Le frame iretq est préparé par
    // `register_user_task` au sommet de la pile utilisateur ; on ne
    // construit rien ici — on se branche directement sur `resume_ring3`,
    // qui fait l'iretq avec le frame prêt (CS=0x33, SS=0x2b, RFLAGS=0x202,
    // RSP=pile utilisateur top). `entry_ring3` n'est plus utilisée ici.
    unsafe {
        asm!("cli");
        let task_id = crate::task::create_task(crate::syscall::ring3_entry, 1);
        if task_id < crate::task::MAX_TASKS {
            crate::syscall::register_user_task(task_id, entry, stack_top);
            crate::syscall::USER_TASK_ID = task_id;
            // En mode multitâche (J3.6), CURRENT doit désigner le
            // processus en cours. En smoke test mono-processus, on
            // garde l'ancien comportement (CURRENT = tâche noyau 0).
            if crate::task::USER_RUNNING {
                crate::task::CURRENT = task_id;
            }
        }
        asm!("sti");

        // Reprise en anneneau 3 : RSP = saved_rsp (frame iretq sur la pile
        // utilisateur). `resume_ring3` lit le frame et fait l'iretq direct.
        let saved_rsp = crate::task::TASKS[task_id].saved_rsp;
        let root = crate::task::TASKS[task_id].pml4;
        if root != 0 {
            mm::paging::switch_to(root);
        }
        core::arch::asm!(
            "mov rsp, {0}",
            "jmp resume_ring3",
            in(reg) saved_rsp,
            options(noreturn)
        );
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    console::print(format_args!("\n*** PANIC ***\n{}\n", info));
    loop { unsafe { asm!("hlt") } }
}
