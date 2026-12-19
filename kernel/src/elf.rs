static mut DYN_BASE: u64 = 0x0000_0400_0000;
/* ============================================================
 * elf.rs — chargeur ELF64 pour exécutables userland (J3.3/J3.4)
 * ============================================================ */

use core::mem::size_of;
use crate::console;

/* ------------------------------------------------------------
 * Structures ELF64.
 * ------------------------------------------------------------ */

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Elf64Ehdr {
    pub e_ident: [u8; 16],
    pub e_type: u16,
    pub e_machine: u16,
    pub e_version: u32,
    pub e_entry: u64,
    pub e_phoff: u64,
    pub e_shoff: u64,
    pub e_flags: u32,
    pub e_ehsize: u16,
    pub e_phentsize: u16,
    pub e_phnum: u16,
    pub e_shentsize: u16,
    pub e_shnum: u16,
    pub e_shstrndx: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Elf64Phdr {
    pub p_type: u32,
    pub p_flags: u32,
    pub p_offset: u64,
    pub p_vaddr: u64,
    pub p_paddr: u64,
    pub p_filesz: u64,
    pub p_memsz: u64,
    pub p_align: u64,
}
#[repr(C)]
pub struct Elf64Shdr {
    pub sh_name: u32,
    pub sh_type: u32,
    pub sh_flags: u64,
    pub sh_addr: u64,
    pub sh_offset: u64,
    pub sh_size: u64,
    pub sh_link: u32,
    pub sh_info: u32,
    pub sh_addralign: u64,
    pub sh_entsize: u64,
}

#[repr(C)]
pub struct Elf64Rela {
    pub r_offset: u64,
    pub r_info: u64,
    pub r_addend: i64,
}


/* ------------------------------------------------------------
 * Constantes ELF.
 * ------------------------------------------------------------ */

const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
const ET_DYN: u16 = 3;
const ET_EXEC: u16 = 2;
const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;
const EM_X86_64: u16 = 62;

const PT_LOAD: u32 = 1;
const PT_PHDR: u32 = 6;
const PT_INTERP: u32 = 3;
const PT_TLS: u32 = 7;

// Adresse de compatibilité rencontrée dans BusyBox statique musl 1.36.1 :
// son CRT efface un petit bloc TLS à 0x658880, sans PT_TLS ni PT_LOAD qui le
// couvrent. On réserve la page 4 Kio qui contient ce bloc.
const MUSL_STATIC_TLS_FALLBACK: u64 = 0x0000_0000_0065_8000;

const PF_X: u32 = 1;

const PAGE_SIZE: usize = 0x1000;

// --- Vecteur auxiliaire (auxv) ---
const AT_NULL: u64 = 0;
const AT_PHDR: u64 = 3;
const AT_PHENT: u64 = 4;
const AT_PHNUM: u64 = 5;
const AT_BASE: u64 = 7;
const AT_ENTRY: u64 = 9;
const AT_PAGESZ: u64 = 17;
const AT_RANDOM: u64 = 25;

/* ------------------------------------------------------------
 * Informations sur le binaire chargé.
 * ------------------------------------------------------------ */

pub struct ElfInfo {
    pub entry: u64,
    pub phdr_vaddr: u64,
    pub phnum: u16,
    /// Adresse virtuelle de l'interpréteur (ld-musl), 0 si absent.
    /// Adresse virtuelle du premier segment LOAD (base de l'image).
    pub load_base: u64,
    /// Fin des segments LOAD (alignée page) : base du brk/heap.
    pub brk_base: u64,
    /// Nom de l'interpréteur (chemin NUL-terminé dans le fichier).
    pub interp_name: [u8; 128],
    pub interp_name_len: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AuxvEntry {
    a_type: u64,
    a_val: u64,
}

/* ------------------------------------------------------------
 * Helpers.
 * ------------------------------------------------------------ */

unsafe fn parse_phdr(data: &[u8], off: usize) -> Option<Elf64Phdr> {
    if off + size_of::<Elf64Phdr>() > data.len() {
        return None;
    }
    // Lecture via read_unaligned : le champ de header n'est pas garanti
    // aligne (ELF n'impose que l'alignement du segment, pas des headers).
    Some(core::ptr::read_unaligned(data.as_ptr().add(off) as *const Elf64Phdr))
}

/// Rend une plage en écriture accessible en ring 3, en allouant et en
/// initialisant à zéro les pages manquantes.
unsafe fn ensure_user_writable_range(start: u64, len: u64) -> bool {
    if len == 0 {
        return true;
    }
    let end = match start.checked_add(len) {
        Some(end) => end,
        None => return false,
    };
    let mut page = start & !0xFFF;
    let page_end = match end.checked_add(0xFFF) {
        Some(value) => value & !0xFFF,
        None => return false,
    };
    while page < page_end {
        if !crate::mm::paging::user_accessible(page, true) {
            let phys = match crate::mm::phys::alloc_page() {
                Some(p) => p as u64,
                None => return false,
            };
            core::ptr::write_bytes(
                (phys + crate::mm::paging::HIGHER_HALF) as *mut u8,
                0,
                PAGE_SIZE,
            );
            crate::mm::paging::map_page(
                page,
                phys,
                crate::mm::paging::PRESENT
                    | crate::mm::paging::WRITABLE
                    | crate::mm::paging::USER
                    | crate::mm::paging::NOEXEC,
            );
        }
        page += PAGE_SIZE as u64;
    }
    true
}

/* ------------------------------------------------------------
 * Chargeur ELF64.
 * ------------------------------------------------------------ */

unsafe fn apply_relocations(data: &[u8], load_base: u64) {
    // Parse les sections pour trouver .rela.dyn et .relr.dyn.
    let ehdr = &*(data.as_ptr() as *const Elf64Ehdr);
    let shoff = ehdr.e_shoff as usize;
    let shnum = ehdr.e_shnum as usize;
    let shentsize = ehdr.e_shentsize as usize;
    if shoff == 0 || shnum == 0 { return; }
    let shstrndx = ehdr.e_shstrndx as usize;
    // string table section
    let strtab_hdr_off = shoff + shstrndx * shentsize;
    let strtab_hdr = &*(data.as_ptr().add(strtab_hdr_off) as *const Elf64Shdr);
    let strtab = data.as_ptr().add(strtab_hdr.sh_offset as usize);

    for i in 0..shnum {
        let shdr_off = shoff + i * shentsize;
        let shdr = &*(data.as_ptr().add(shdr_off) as *const Elf64Shdr);
        if shdr.sh_name == 0 { continue; }
        // nom de la section
        let name_ptr = strtab.add(shdr.sh_name as usize);
        let mut name_len = 0usize;
        loop {
            let b = core::ptr::read_volatile(name_ptr.add(name_len));
            if b == 0 { break; }
            name_len += 1;
        }
        let name = core::str::from_utf8(core::slice::from_raw_parts(name_ptr, name_len)).unwrap_or("");

        if name == ".rela.dyn" {
            let rela_off = shdr.sh_offset as usize;
            let rela_size = shdr.sh_size as usize;
            let ent_size = shdr.sh_entsize as usize;
            if ent_size == 0 { continue; }
            let count = rela_size / ent_size;
            for j in 0..count {
                let rela = &*(data.as_ptr().add(rela_off + j * ent_size) as *const Elf64Rela);
                let r_type = (rela.r_info & 0xFFFFFFFF) as u32;
                if r_type == 8 { // R_X86_64_RELATIVE
                    let addr = load_base + rela.r_offset;
                    let val = load_base as i64 + rela.r_addend;
                    unsafe { *(addr as *mut i64) = val; }
                }
            }
        } else if false && name == ".relr.dyn" {
            let relr_off = shdr.sh_offset as usize;
            let relr_size = shdr.sh_size as usize;
            let count = relr_size / 8;
            let mut base: u64 = 0;
            for j in 0..count {
                let entry = *(data.as_ptr().add(relr_off + j * 8) as *const u64);
                if (entry & 1) == 0 {
                    base = load_base + entry;
                    // appliquer la relocation à base
                    let val = load_base as i64;
                    unsafe { *(base as *mut i64) = val; }
                    base += 8;
                } else {
                    let mut b = base;
                    let mut e = entry >> 1;
                    while e != 0 {
                        if (e & 1) != 0 {
                            unsafe { *(b as *mut i64) = load_base as i64; }
                        }
                        b += 8;
                        e >>= 1;
                    }
                    base += 63 * 8; // 63 bits par entrée
                }
            }
        }
    }
}

pub unsafe fn load_elf(data: &[u8]) -> Option<ElfInfo> {
    if data.len() < core::mem::size_of::<Elf64Ehdr>() {
        return None;
    }

    let ehdr = &*(data.as_ptr() as *const Elf64Ehdr);

    if ehdr.e_ident[0..4] != ELF_MAGIC {
        console::print(format_args!("load_elf: FAIL bad magic\n"));
        return None;
    }
    if ehdr.e_ident[4] != ELFCLASS64 {
        console::print(format_args!("load_elf: FAIL bad class\n"));
        return None;
    }
    if ehdr.e_ident[5] != ELFDATA2LSB {
        console::print(format_args!("load_elf: FAIL bad endian\n"));
        return None;
    }
    if ehdr.e_machine != EM_X86_64 {
        console::print(format_args!("load_elf: FAIL bad machine={}\n", ehdr.e_machine));
        return None;
    }
    if ehdr.e_type != ET_EXEC && ehdr.e_type != ET_DYN {
        return None;
    }
    if ehdr.e_phentsize as usize != size_of::<Elf64Phdr>() {
        return None;
    }

    let phoff = ehdr.e_phoff as usize;
    let phnum = ehdr.e_phnum;

    let mut phdr_vaddr: u64 = 0;
    let is_dyn = ehdr.e_type == ET_DYN;
    let mut load_base: u64 = 0;
    if is_dyn {
        unsafe {
            load_base = DYN_BASE;
            DYN_BASE += 0x0100_0000;
        }
    }
    let mut interp_name: [u8; 128] = [0; 128];
    let mut interp_name_len: usize = 0;

    // Premier passage : repérer PT_INTERP et la base de chargement.
    for i in 0..phnum as usize {
        let off = phoff + i * size_of::<Elf64Phdr>();
        let phdr = parse_phdr(data, off)?;

        match phdr.p_type {
            PT_PHDR => {
                // En ET_DYN, les headers sont mappés à load_base + p_vaddr.
                // Sans cela, AT_PHDR pointe sur la table avant son chargement.
                phdr_vaddr =
                    if is_dyn { load_base + phdr.p_vaddr } else { phdr.p_vaddr };
            }
            PT_INTERP => {
                // Le nom est une chaîne NUL-terminée dans le fichier.
                let start = phdr.p_offset as usize;
                let end = core::cmp::min(start + phdr.p_filesz as usize, data.len());
                let mut n = 0usize;
                let mut i = start;
                while i < end && n < 127 && data[i] != 0 {
                    interp_name[n] = data[i];
                    n += 1;
                    i += 1;
                }
                interp_name_len = n;
            }
            PT_LOAD => {
                if load_base == 0 && !is_dyn {
                    load_base = phdr.p_vaddr;
                }
            }
            _ => {}
        }
    }

    // Calculer phdr_vaddr si PT_PHDR absent.
    if phdr_vaddr == 0 {
        // Trouver le premier PT_LOAD.
        for i in 0..phnum as usize {
            let off = phoff + i * size_of::<Elf64Phdr>();
            let phdr = parse_phdr(data, off)?;
            if phdr.p_type == 1 { // PT_LOAD
                let base = if is_dyn { load_base } else { 0 };
                phdr_vaddr = base + phdr.p_vaddr + (ehdr.e_phoff - phdr.p_offset);
                break;
            }
        }
    }

    let mut data_end: u64 = 0;

    // Deuxième passage : charger les segments LOAD.
    for i in 0..phnum as usize {
        let off = phoff + i * size_of::<Elf64Phdr>();
        let phdr = parse_phdr(data, off)?;

        // W8 : congruence p_vaddr ≡ p_offset (mod page) — invariant ELF
        // pour les segments LOAD; un desync = header corrompu.
        if phdr.p_type == PT_LOAD
            && (phdr.p_vaddr as usize) % PAGE_SIZE != (phdr.p_offset as usize) % PAGE_SIZE
        {
            return None;
        }

        match phdr.p_type {
            PT_LOAD => {
                let mut page_flags = crate::mm::paging::PRESENT
                    | crate::mm::paging::WRITABLE
                    | crate::mm::paging::USER;
                if phdr.p_flags & PF_X == 0 {
                    page_flags |= crate::mm::paging::NOEXEC;
                }

                let seg_vaddr = if is_dyn { load_base + phdr.p_vaddr } else { phdr.p_vaddr };
                let seg_offset = phdr.p_offset as usize;
                let filesz = phdr.p_filesz as usize;
                let memsz = phdr.p_memsz as usize;
                if filesz > memsz
                    || seg_offset.checked_add(filesz).map_or(true, |end| end > data.len())
                    || seg_vaddr.checked_add(memsz as u64).is_none()
                {
                    return None;
                }
                data_end = core::cmp::max(data_end, seg_vaddr + memsz as u64);
                let page_base = seg_vaddr & !((PAGE_SIZE as u64) - 1);
                let page_offset_in_seg = (seg_vaddr - page_base) as usize;
                let total_size = memsz.checked_add(page_offset_in_seg)?;
                let num_pages = total_size.checked_add(PAGE_SIZE - 1)? / PAGE_SIZE;

                for page_idx in 0..num_pages {
                    let page_vaddr = page_base + page_idx as u64 * PAGE_SIZE as u64;

                    let paddr = crate::mm::phys::alloc_page()
                        .expect("ELF: OOM") as u64;

                    // Les octets hors du segment et le BSS commencent à zéro.
                    unsafe {
                        core::ptr::write_bytes(
                            (paddr + crate::mm::paging::HIGHER_HALF) as *mut u8,
                            0,
                            PAGE_SIZE,
                        );
                    }
                    crate::mm::paging::map_page(page_vaddr, paddr, page_flags);
                }

                // Copier exactement p_filesz octets à p_vaddr. Le BSS a déjà
                // été initialisé à zéro avec les pages, y compris les segments
                // dont p_vaddr n'est pas aligné sur une page.
                if filesz != 0 {
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            data.as_ptr().add(seg_offset),
                            seg_vaddr as *mut u8,
                            filesz,
                        );
                    }
                }
            }
            _ => {
                // Segment ignoré (ex : PT_NOTE en phase J3.5).
            }
        }
    }

    // Traiter PT_TLS après tous les PT_LOAD, quel que soit l'ordre des
    // en-têtes de programme. En ELF standard, TLS est souvent déjà dans un
    // LOAD ; cette passe couvre aussi les images qui l'omettent du LOAD.
    for i in 0..phnum as usize {
        let phdr = parse_phdr(data, phoff + i * size_of::<Elf64Phdr>())?;
        if phdr.p_type != PT_TLS {
            continue;
        }
        let filesz = phdr.p_filesz;
        let memsz = phdr.p_memsz;
        let offset = usize::try_from(phdr.p_offset).ok()?;
        if filesz > memsz
            || offset.checked_add(usize::try_from(filesz).ok()?).map_or(true, |end| end > data.len())
        {
            return None;
        }
        let tls_vaddr = if is_dyn { load_base.checked_add(phdr.p_vaddr)? } else { phdr.p_vaddr };
        let tls_end = tls_vaddr.checked_add(memsz)?;
        data_end = core::cmp::max(data_end, tls_end);
        // Le TLS est déjà couvert par un PT_LOAD (cas standard) : le
        // chargeur a copié le fichier et zéroé la memsz. Réappliquer le
        // TLS risque d'écraser des données chargées (et d'écrire dans un
        // espace d'adressage qui n'est pas celui du programme) : on ne
        // le fait que si aucun LOAD ne couvre la plage.
        let mut covered = false;
        for j in 0..phnum as usize {
            let ph = match parse_phdr(data, phoff + j * size_of::<Elf64Phdr>()) {
                Some(ph) => ph,
                None => return None,
            };
            if ph.p_type != PT_LOAD {
                continue;
            }
            let start = if is_dyn {
                match load_base.checked_add(ph.p_vaddr) {
                    Some(v) => v,
                    None => continue,
                }
            } else {
                ph.p_vaddr
            };
            let end = match start.checked_add(ph.p_memsz) {
                Some(e) => e,
                None => continue,
            };
            if tls_vaddr >= start && tls_end <= end {
                covered = true;
                break;
            }
        }
        if !covered {
            if !ensure_user_writable_range(tls_vaddr, memsz) {
                return None;
            }
            if filesz != 0 {
                core::ptr::copy_nonoverlapping(
                    data.as_ptr().add(offset),
                    tls_vaddr as *mut u8,
                    filesz as usize,
                );
            }
            if memsz > filesz {
                core::ptr::write_bytes(
                    (tls_vaddr + filesz) as *mut u8,
                    0,
                    (memsz - filesz) as usize,
                );
            }
        }
    }

    // Certains BusyBox statiques musl référencent `__libc_tls` à 0x658880
    // sans décrire cette plage dans PT_LOAD. Réserver cette page de
    // compatibilité ; si un LOAD la couvre déjà, la conserver telle quelle.
    if !ensure_user_writable_range(MUSL_STATIC_TLS_FALLBACK, PAGE_SIZE as u64) {
        return None;
    }

    if is_dyn {
        apply_relocations(data, load_base);
    }

    let brk_base = if data_end == 0 {
        0x6000_0000
    } else {
        (data_end + 0xFFF) & !0xFFF
    };

    Some(ElfInfo {
        entry: if is_dyn { load_base + ehdr.e_entry } else { ehdr.e_entry },
        phdr_vaddr,
        phnum,
        load_base,
        brk_base,
        interp_name,
        interp_name_len,
    })
}

/* ------------------------------------------------------------
 * Construction de la pile initiale (argc/argv/envp/auxv).
 * ------------------------------------------------------------ */

pub unsafe fn build_stack(
    stack_base_vaddr: u64,
    num_pages: usize,
    name: &str,
    elf: &ElfInfo,
    interp_base: u64,
) -> u64 {
    build_stack_with_args(stack_base_vaddr, num_pages, &[name], elf, interp_base)
}

/// Construit la pile Linux initiale avec les arguments fournis.
/// Les chaînes argv sont copiées dans la pile et terminées par NUL.
pub unsafe fn build_stack_with_args(
    stack_base_vaddr: u64,
    _num_pages: usize,
    args: &[&str],
    elf: &ElfInfo,
    interp_base: u64,
) -> u64 {
    const ARG_MAX: usize = 32;

    let argc = args.len().min(ARG_MAX);
    let mut argv: [u64; ARG_MAX] = [0; ARG_MAX];
    let envc: usize = 0;
    let mut auxv: [AuxvEntry; 16] = [AuxvEntry { a_type: 0, a_val: 0 }; 16];
    // Auxv complet (glibc/musl lisent AT_HWCAP/CLKTCK/UID/GID/SECURE,
    // AT_EXECFN/AT_PLATFORM) : les entrées manquantes faisaient échouer
    // le chemin de sortie de la libc (crash #PF après write()).
    const AT_HWCAP: u64 = 16;
    const AT_CLKTCK: u64 = 17;
    const AT_UID: u64 = 11;
    const AT_EUID: u64 = 12;
    const AT_GID: u64 = 13;
    const AT_EGID: u64 = 14;
    const AT_PLATFORM: u64 = 15;
    const AT_SECURE: u64 = 23;
    const AT_EXECFN: u64 = 31;
    const PLATFORM: &[u8] = b"x86_64\0";

    let aux_count: usize = 16; // 7 de base + AT_PLATFORM/AT_EXECFN + numeriques

    auxv[0] = AuxvEntry { a_type: AT_PHDR, a_val: elf.phdr_vaddr };
    auxv[1] = AuxvEntry { a_type: AT_PHENT, a_val: size_of::<Elf64Phdr>() as u64 };
    auxv[2] = AuxvEntry { a_type: AT_PHNUM, a_val: elf.phnum as u64 };
    auxv[3] = AuxvEntry { a_type: AT_BASE, a_val: interp_base };
    auxv[4] = AuxvEntry { a_type: AT_PAGESZ, a_val: PAGE_SIZE as u64 };
    auxv[5] = AuxvEntry { a_type: AT_ENTRY, a_val: elf.entry };

    let argv_strings_size: usize = args[..argc].iter().map(|arg| arg.len() + 1).sum();
    let strings_size: usize = argv_strings_size + PLATFORM.len();
    let args_size = 8 + (argc + 1) * 8 + (envc + 1) * 8 + (aux_count + 1) * 16;
    let stack_top = (stack_base_vaddr - args_size as u64 - strings_size as u64 - 16) & !0xF;
    let random_addr = stack_top + args_size as u64 + strings_size as u64;
    let argv0_addr = stack_top + args_size as u64;
    let platform_addr = stack_top + args_size as u64 + argv_strings_size as u64;

    auxv[6] = AuxvEntry { a_type: AT_RANDOM, a_val: random_addr };
    auxv[7] = AuxvEntry { a_type: AT_HWCAP, a_val: 0 };
    auxv[8] = AuxvEntry { a_type: AT_CLKTCK, a_val: 100 };
    auxv[9] = AuxvEntry { a_type: AT_UID, a_val: 0 };
    auxv[10] = AuxvEntry { a_type: AT_EUID, a_val: 0 };
    auxv[11] = AuxvEntry { a_type: AT_GID, a_val: 0 };
    auxv[12] = AuxvEntry { a_type: AT_EGID, a_val: 0 };
    auxv[13] = AuxvEntry { a_type: AT_SECURE, a_val: 0 };
    auxv[14] = AuxvEntry { a_type: AT_PLATFORM, a_val: platform_addr };
    auxv[15] = AuxvEntry { a_type: AT_EXECFN, a_val: argv0_addr };

    // 1) En-tête de la pile (depuis le haut vers le bas) :
    //    [stack_top]            argc
    //    [stack_top+8]          argv[0] -> chaine programme
    //    [stack_top+16]         argv[1] = NULL
    //    [stack_top+24]         envp[0] = NULL
    //    [stack_top+32..]       auxv[0..aux_idx]  + AT_NULL final
    //    [après la table]       chaînes argv (pile croissante en adresse)
    // TAILLE EXACTE du contenu de la pile (en octets) :
    //   argc (1 mot) +
    //   argv (argc pointeurs + NULL final) +
    //   envp (envc pointeurs + NULL final) +
    //   auxv (aux_count entries + paire AT_NULL)
    // Les chaînes sont placées au-dessus de la table initiale afin que la
    // croissance normale de la pile vers le bas ne les écrase pas.
    // Ecriture des arguments (argc, argv, envp, auxv) du haut vers le bas.
    let mut sp = stack_top as *mut u64;
    *sp = argc as u64; sp = sp.add(1);
    for i in 0..argc { *sp = argv[i]; sp = sp.add(1); }
    *sp = 0; sp = sp.add(1); // argv[1] = NULL (envc = 0)
    for _i in 0..envc { *sp = 0; sp = sp.add(1); }
    *sp = 0; sp = sp.add(1); // envp terminateur
    for i in 0..aux_count {
        *sp = auxv[i].a_type; sp = sp.add(1);
        *sp = auxv[i].a_val; sp = sp.add(1);
    }
    *sp = AT_NULL; sp = sp.add(1);
    *sp = 0; // valeur du terminateur AT_NULL

    // 2) Placer les chaînes après le tableau, vers les adresses hautes.
    let mut string_addr = stack_top + args_size as u64;
    for (i, arg) in args[..argc].iter().enumerate() {
        argv[i] = string_addr;
        let dst = string_addr as *mut u8;
        core::ptr::copy_nonoverlapping(arg.as_bytes().as_ptr(), dst, arg.len());
        *dst.add(arg.len()) = 0;
        string_addr += (arg.len() + 1) as u64;
    }
    // Chaîne AT_PLATFORM juste après les argv (string_addr == platform_addr).
    core::ptr::copy_nonoverlapping(PLATFORM.as_ptr(), string_addr as *mut u8, PLATFORM.len());
    let (ticks_low, ticks_high): (u32, u32);
    core::arch::asm!("rdtsc", out("eax") ticks_low, out("edx") ticks_high, options(nomem, nostack, preserves_flags));
    let seed = ((ticks_high as u64) << 32) | ticks_low as u64;
    let random = random_addr as *mut u64;
    *random = seed ^ elf.entry.rotate_left(17);
    *random.add(1) = seed.rotate_left(29) ^ stack_base_vaddr;
    let argv_dst = (stack_top + 8) as *mut u64;
    for i in 0..argc {
        *argv_dst.add(i) = argv[i];
    }

    console::print(format_args!(
        "J4.4 build_stack stack_base={:#x} name={:?} phdr={:#x} phnum={} entry={:#x} stack_top={:#x}\n",
        stack_base_vaddr, args.first().copied().unwrap_or(""), elf.phdr_vaddr, elf.phnum, elf.entry, stack_top
    ));
    stack_top
}
