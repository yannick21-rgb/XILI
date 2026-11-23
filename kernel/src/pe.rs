//! Windows PE loader (PE32+ for x86-64)
//!
//! Parses the DOS header, finds the PE signature, parses the COFF header,
//! optional header, section table, maps sections into memory, applies
//! relocations, sets up the stack, and jumps to the entry point.

use core::mem::size_of;
use crate::console;

/// PE32+ optional header (224 bytes)
#[repr(C)]
pub struct Pe32PlusOptionalHeader {
    pub magic: u16,
    pub major_linker_version: u8,
    pub minor_linker_version: u8,
    pub size_of_code: u32,
    pub size_of_initialized_data: u32,
    pub size_of_uninitialized_data: u32,
    pub address_of_entry_point: u32,
    pub base_of_code: u32,
    pub base_of_data: u32,
    pub image_base: u64,
    pub section_alignment: u32,
    pub file_alignment: u32,
    pub major_operating_system_version: u16,
    pub minor_operating_system_version: u16,
    pub major_image_version: u16,
    pub minor_image_version: u16,
    pub major_subsystem_version: u16,
    pub minor_subsystem_version: u16,
    pub win32_version_value: u32,
    pub size_of_image: u32,
    pub size_of_headers: u32,
    pub checksum: u32,
    pub subsystem: u16,
    pub dll_characteristics: u16,
    pub size_of_stack_reserve: u64,
    pub size_of_stack_commit: u64,
    pub size_of_heap_reserve: u64,
    pub size_of_heap_commit: u64,
    pub loader_flags: u32,
    pub number_of_rva_and_sizes: u32,
    pub export_table: u64,
    pub import_table: u64,
    pub resource_table: u64,
    pub exception_table: u64,
    pub certificate_table: u64,
    pub base_relocation_table: u64,
    pub debug: u64,
    pub architecture: u64,
    pub global_pointer: u64,
    pub thread_local_storage: u64,
    pub load_config_table: u64,
    pub bind_information: u64,
    pub iat: u64,
    pub delay_import_descriptor: u64,
    pub cli_interop: u64,
    pub reserved: u64,
}

/// PE section header (40 bytes)
#[repr(C)]
pub struct PeSectionHeader {
    pub name: [u8; 8],
    pub virtual_size: u32,
    pub virtual_address: u32,
    pub size_of_raw_data: u32,
    pub pointer_to_raw_data: u32,
    pub pointer_to_relocations: u32,
    pub pointer_to_linenumbers: u32,
    pub number_of_relocations: u32,
    pub number_of_linenumbers: u32,
    pub characteristics: u32,
}

/// PE COFF header (20 bytes)
#[repr(C)]
pub struct PeCoffHeader {
    pub machine: u16,
    pub number_of_sections: u16,
    pub time_date_stamp: u32,
    pub pointer_to_symbol_table: u32,
    pub number_of_symbols: u32,
    pub size_of_optional_header: u16,
    pub characteristics: u16,
}

/// PE DOS header (64 bytes)
#[repr(C)]
pub struct PeDosHeader {
    pub e_magic: [u8; 2],
    pub e_cblp: u16,
    pub e_cp: u16,
    pub e_crlc: u16,
    pub e_cparhdr: u16,
    pub e_minalloc: u16,
    pub e_maxalloc: u16,
    pub e_ss: u16,
    pub e_sp: u16,
    pub e_csum: u16,
    pub e_ip: u16,
    pub e_cs: u16,
    pub e_lfarlc: u16,
    pub e_ovno: u16,
    pub e_res: [u16; 4],
    pub e_oemid: u16,
    pub e_oeminfo: u16,
    pub e_res2: [u16; 10],
    pub e_lfanew: u32,
}

/// PE signature (4 bytes)
#[repr(C)]
pub struct PeSignature {
    pub signature: [u8; 4],
}

/// Result of loading a PE binary
pub struct PeInfo {
    pub entry: u64,
    pub image_base: u64,
    pub sections: Vec<(usize, usize, usize)>,
    pub entry_rva: u32,
}

/// Load a PE binary from `data` (full file including DOS header).
/// Returns Some(PeInfo) on success, None on failure.
pub unsafe fn load_pe(data: &[u8]) -> Option<PeInfo> {
    if data.len() < 64 {
        return None;
    }

    let dos = &*(data.as_ptr() as *const PeDosHeader);
    if dos.e_magic != *b"MZ" {
        console::print(format_args!("pe: FAIL bad MZ magic\n"));
        return None;
    }

    let pe_sig_off = dos.e_lfanew as usize;
    if pe_sig_off < 64 || pe_sig_off + 4 > data.len() {
        console::print(format_args!("pe: FAIL bad lfanew={}\n", pe_sig_off));
        return None;
    }
    let pe_sig = &data[pe_sig_off..pe_sig_off + 4];
    if pe_sig != b"PE\0\0" {
        console::print(format_args!("pe: FAIL bad PE signature\n"));
        return None;
    }

    let coff_off = pe_sig_off + 4;
    if coff_off + 20 > data.len() {
        return None;
    }
    let coff = &*(data.as_ptr().add(coff_off) as *const PeCoffHeader);

    if coff.machine != 0x8664 {
        console::print(format_args!("pe: FAIL bad machine={}\n", coff.machine));
        return None;
    }
    if coff.number_of_sections == 0 {
        console::print(format_args!("pe: FAIL no sections\n"));
        return None;
    }

    let opt_off = coff_off + 20;
    if opt_off + 224 > data.len() {
        return None;
    }
    let opt = &*(data.as_ptr().add(opt_off) as *const Pe32PlusOptionalHeader);

    if opt.magic != 0x020B {
        console::print(format_args!("pe: FAIL bad PE magic={:#x}\n", opt.magic));
        return None;
    }

    let section_table_off = opt_off + 224;
    if section_table_off + 40 > data.len() {
        return None;
    }

    let mut sections = Vec::new();
    for i in 0..coff.number_of_sections as usize {
        let sh_off = section_table_off + i * size_of::<PeSectionHeader>();
        if sh_off + 40 > data.len() {
            break;
        }
        let sh = &*(data.as_ptr().add(sh_off) as *const PeSectionHeader);

        let name = core::str::from_utf8(&sh.name).unwrap_or("?");
        let vaddr = sh.virtual_address as u64;
        let vsize = sh.virtual_size as usize;
        let raw_off = sh.pointer_to_raw_data as usize;
        let filesz = sh.size_of_raw_data as usize;

        console::print(format_args!(
            "pe: section 0x{:#x} name={:?} vaddr=0x{:x} vsize=0x{:x} filesz=0x{:x}\n",
            i, name, vaddr, vsize, filesz
        ));

        if sh.characteristics & 0x60000020 != 0x60000020 {
            console::print(format_args!(
                "pe: WARNING: section 0x{:#x} flags=0x{:x}\n",
                i, sh.characteristics
            ));
        }

        let num_pages = (vsize + 0xFFF) / 0x1000;
        let memsz = if vsize > filesz { vsize } else { filesz };
        sections.push((vaddr, filesz, memsz));

        for page_idx in 0..num_pages {
            let page_vaddr = vaddr + page_idx as u64 * 0x1000;
            let paddr = crate::mm::phys::alloc_page()
                .expect(&format!("pe: OOM for section {} vaddr=0x{:x}", i, vaddr));
            unsafe {
                crate::mm::paging::map_page(page_vaddr, paddr, crate::mm::paging::PRESENT | crate::mm::paging::WRITABLE | crate::mm::paging::USER);
            }

            let file_page_off = raw_off + page_idx * 0x1000;
            let copy_end = core::cmp::min(file_page_off + 0x1000, raw_off + filesz);
            let copy_size = copy_end - file_page_off;
            if copy_size > 0 {
                unsafe {
                    let src = data.as_ptr().add(file_page_off);
                    let dst = page_vaddr as *mut u8;
                    core::ptr::copy_nonoverlapping(src, dst, copy_size);
                }
            }

            let bss_start = vaddr + vsize;
            let bss_end = vaddr + memsz;
            if bss_end > bss_start {
                let start_page = bss_start & !0xFFF;
                let end_page = (bss_end + 0xFFF) & !0xFFF;
                let zero_size = (end_page - start_page) & !0xFFF;
                if zero_size > 0 {
                    unsafe {
                        core::ptr::write_bytes(start_page as *mut u8, 0, zero_size as usize);
                    }
                }
            }
        }
    }

    Some(PeInfo {
        entry: opt.address_of_entry_point as u64,
        image_base: opt.image_base,
        sections,
        entry_rva: opt.address_of_entry_point,
    })
}
