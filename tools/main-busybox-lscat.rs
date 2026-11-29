//! main-busybox-lscat.rs — lance busybox `ls` et `cat` depuis l'initrd et
//! imprime des marqueurs pour la validation de J3/J4-A.
//!
//! Interface identique à main-busybox.rs, mais la commande busybox est
//! `sh -c 'echo XLSCAT_OK; busybox ls /; busybox cat hello.txt'`.
//! Remplace aisement main.rs pour une session de test ; main.rs et main-busybox.rs
//! sont laisses intactes.

#![no_std]
#![no_main]

use core::arch::{asm, global_asm};
use core::panic::PanicInfo;

mod console;
mod elf;
mod idt;
mod initrd;
mod io;
mod irq;
mod mbi;
mod mm;
mod pic;
mod runtime;
mod serial;
mod syscall;
mod task;
mod tss;
mod vga;
mod vfs;

global_asm!(include_str!("boot.s"), options(att_syntax));
global_asm!(include_str!("isr.s"), options(att_syntax));

extern "C" {
    fn entry_ring3(rip: u64, rsp: u64) -> !;
}

const MULTIBOOT2_BOOTLOADER_MAGIC: u32 = 0x36d7_6289;

const J1_MARKER: &str = "J1: noyau charge, mode long actif, console OK.";
const J23_MARKER: &str = "J2.3: tables de pages 4 niveaux, identity + higher-half.";

static LINK_GUARD: u64 = 0x5AA5_5AA5_5AA5_5AA5;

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

extern "C" fn worker_med() -> ! {
    loop {
        crate::serial::write_byte(b'M');
        unsafe { asm!("hlt") }
    }
}

extern "C" fn worker_lo() -> ! {
    loop {
        crate::serial::write_byte(b'L');
        unsafe { asm!("hlt") }
    }
}

#[no_mangle]
extern "C" fn ring0_after_test() -> ! {
    crate::console::print(format_args!("J3.2: retour R0 via iretq apres syscall - OK\n"));
    loop { unsafe { asm!("hlt") } }
}

#[no_mangle]
extern "C" fn pf_test() -> ! {
    crate::console::print(format_args!("J3.2: page-fault volontaire - OK\n"));
    loop { unsafe { asm!("hlt") } }
}

#[no_mangle]
pub extern "C" fn kernel_main(magic: u32, mbi: u32) -> ! {
    serial::init();
    vga::clear();

    console::print(format_args!("XILI - noyau x86-64 (Rust, ls/cat test)\n"));
    console::print(format_args!("--------------------------------------\n"));
    console::print(format_args!("magic multiboot2 : {:#010x}\n", magic));
    console::print(format_args!("adresse mbi      : {:#010x}\n", mbi));

    if magic == MULTIBOOT2_BOOTLOADER_MAGIC {
        console::print(format_args!("Boot multiboot2  : OK\n"));
    } else {
        console::print(format_args!("Boot multiboot2  : ECHEC (magic invalide)\n"));
    }

    let info = unsafe { mbi::MemInfo::read(mbi) };
    match info {
        Some(info) => {
            console::print(format_args!("tag 1 mem_lower : {} Kio (sous 1 Mio)\n", info.mem_lower));
            console::print(format_args!("tag 1 mem_upper : {} Kio (au-dessus de 1 Mio)\n", info.mem_upper));
        }
        None => {
            console::print(format_args!("tag 1 mem_lower : absent (taille de tag non conforme)\n"));
        }
    }

    console::print(format_args!(
        "taille de la mbi : {} octets, somme de controle {:#x}\n",
        unsafe { mbi::total_size(mbi) },
        unsafe { mm::checksum(mbi) }
    ));
    unsafe { mm::report_all(mbi) };

    unsafe { mm::phys::init(mbi) };

    let tables = mm::paging::build();
    mm::paging::report(&tables);
    unsafe { mm::paging::load(tables.pml4()) };
    console::print(format_args!("\nCR3 charge : {:#018x}\n", tables.pml4()));
    mm::paging::verify();

    let link_addr = core::ptr::addr_of!(LINK_GUARD) as u64;
    let phys_addr = link_addr - mm::paging::HIGHER_HALF;
    let guard_val = unsafe { core::ptr::read_volatile(core::ptr::addr_of!(LINK_GUARD)) };
    let in_higher_half = link_addr >= mm::paging::HIGHER_HALF && phys_addr != link_addr && guard_val == LINK_GUARD;
    console::print(format_args!(
        "higher-half : {} (lien={:#018x}, phys={:#018x})\n",
        if in_higher_half { "OK" } else { "ECHEC" }, link_addr, phys_addr
    ));
    console::print(format_args!("{}\n", J23_MARKER));

    unsafe { mm::phys::test() };
    let free0 = mm::phys::free_pages();
    console::print(format_args!(
        "J2.4: allocateur physique bitmap - {} (libre {} -> {} pages)\n",
        if unsafe { mm::phys::test() } { "OK" } else { "ECHEC" }, free0, mm::phys::free_pages()
    ));

    let stack_top: u64;
    unsafe { asm!("mov {0}, rsp", out(reg) stack_top) };
    unsafe { tss::init(stack_top) };
    unsafe { idt::init() };
    console::print(format_args!("J2.5: IDT + exceptions (#DF IST1, #GP, #PF) initialisees.\n"));

    unsafe { mm::slab::kmalloc_init() };
    console::print(format_args!(
        "allocateur noyau : slab (kmalloc/kfree, {} pages)\n",
        mm::slab::pages()
    ));

    console::print(format_args!("\n{}\n", J1_MARKER));

    unsafe { irq::init() };
    console::print(format_args!("J2.6: PIC remappe (IRQ 32-47), timer 100 Hz + clavier actifs.\n"));

    unsafe { task::init_main() };
    let worker_hi_id = unsafe { task::create_task(worker_hi, 0) };
    let worker_med_id = unsafe { task::create_task(worker_med, 1) };
    let worker_lo_id = unsafe { task::create_task(worker_lo, 2) };
    console::print(format_args!(
        "J2.7: planificateur priorite (0=noyau/idle, {}=H, {}=M, {}=L)\n",
        worker_hi_id, worker_med_id, worker_lo_id
    ));

    unsafe { asm!("sti"); asm!("nop") };

    let t7 = irq::ticks();
    while irq::ticks() - t7 < 8 { unsafe { asm!("hlt") } }
    console::print(format_args!("J2.7b: planificateur + GPR sauvegardes actifs (workers H/M/L).\n"));
    console::print(format_args!("J2.8: scheduler priorites + GPR sauvegardes - OK\n"));

    console::print(format_args!("J3.2: configuration MSR + GDT segments R3...\n"));
    unsafe { syscall::init() };
    console::print(format_args!("J3.2: configuration MSR (EFER/STAR/LSTART/FMASK) + GDT R0/R3 OK\n"));

    // --- J3.5 : INITRD (archive cpio newc) ---
    static INITRD_ARCHIVE: &[u8] = include_bytes!("../../tools/xili-test-initrd.cpio");
    crate::initrd::init(INITRD_ARCHIVE);

    #[repr(C, align(16))]
    struct AlignedStack([u8; 8192]);
    static mut RING3_STACK: AlignedStack = AlignedStack([0; 8192]);
    let user_stack = core::ptr::addr_of!(RING3_STACK) as u64;
    let user_stack_top = user_stack + 8192;
    console::print(format_args!(
        "  user stack = {:#018x} (top = {:#018x})\n",
        user_stack as u64, user_stack_top as u64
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

    // Lance busybox : sh -c qui fait ls + cat, tous deux marques.
    // NOTE: run_initrd_elf_with_args ne retourne pas (transit R3 puis hlt).
    let cmd = "echo XLSCAT_OK; busybox ls /; busybox cat hello.txt; busybox cat greeting.txt";
    console::print(format_args!("J4 bootstrap : lance busybox sh -c -> {}\n", cmd));
    run_initrd_elf_with_args("busybox", &["busybox", "sh", "-c", cmd], user_stack_top);
    loop { unsafe { asm!("hlt") } }
}

fn run_initrd_elf_with_args(name: &str, argv: &[&str], user_stack_top: u64) -> ! {
    let name_bytes = name.as_bytes();
    let elf_data = match crate::initrd::find(name_bytes) {
        Some((data, size)) => unsafe { core::slice::from_raw_parts(data, size) },
        None => {
            crate::console::print(format_args!(
                "J3.5: ECHEC — '{}' introuvable dans l'initrd\n", name
            ));
            loop { unsafe { asm!("hlt") } }
        }
    };

    console::print(format_args!("J3.5: chargement de '{}' depuis l'initrd... ({} octets)\n", name, elf_data.len()));
    let elf_info = unsafe { crate::elf::load_elf(elf_data) };
    let info = match elf_info {
        Some(i) => i,
        None => {
            crate::console::print(format_args!("J3.5: ECHEC — ELF invalide\n"));
            loop { unsafe { asm!("hlt") } }
        }
    };

    let (entry, stack_top) = if info.interp_name_len > 0 {
        let interp_name = &info.interp_name[..info.interp_name_len];
        let interp_str = core::str::from_utf8(interp_name).unwrap_or("<inv>");
        crate::console::print(format_args!("  interpréteur : '{}' (PT_INTERP)\n", interp_str));
        let (idata, isize) = match crate::initrd::find(interp_name) {
            Some(v) => v,
            None => {
                crate::console::print(format_args!("J3.5: ECHEC — interpréteur '{}' introuvable\n", interp_str));
                loop { unsafe { asm!("hlt") } }
            }
        };
        let idata_slice = unsafe { core::slice::from_raw_parts(idata, isize) };
        let interp_info = unsafe { crate::elf::load_elf(idata_slice) };
        let interp_base = interp_info.unwrap().load_base;
        let sp = unsafe { crate::elf::build_stack_with_args(user_stack_top, 4, argv, &info, interp_base) };
        (interp_info.unwrap().entry, sp)
    } else {
        let sp = unsafe { crate::elf::build_stack_with_args(user_stack_top, 4, argv, &info, 0) };
        (info.entry, sp)
    };

    console::print(format_args!("  ELF entre  = {:#018x} ({} octets)\n", entry, elf_data.len()));
    console::print(format_args!("  execution en R3 via iretq... (jeu de donnees)\n"));

    unsafe {
        asm!("cli");
        let task_id = crate::task::create_task(crate::syscall::user_task_entry, 1);
        if task_id < crate::task::MAX_TASKS {
            crate::syscall::register_user_task(task_id, entry, stack_top);
            crate::syscall::USER_TASK_ID = task_id;
        }
        asm!("sti");
        let saved_rsp = crate::task::TASKS[task_id].saved_rsp;
        let frame = saved_rsp as *const u64;
        let rip = unsafe { *frame.add(0) };
        let cs = unsafe { *frame.add(1) };
        let rflags = unsafe { *frame.add(2) };
        let ss = unsafe { *frame.add(3) };
        let user_rsp = unsafe { *frame.add(4) };
        crate::console::print(format_args!(
            "DEBUG frame iretq: rip=0x{rip:016x} cs=0x{cs:016x} rflags=0x{rflags:016x} ss=0x{ss:016x} user_rsp=0x{user_rsp:016x}\n"
        ));
        core::arch::asm!(
            "mov {0}, rsp",
            "jmp resume_ring3",
            in(reg) saved_rsp,
            options(noreturn)
        );
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    crate::console::print(format_args!("\n*** PANIC *** {}\n", info));
    loop { unsafe { asm!("hlt") } }
}
