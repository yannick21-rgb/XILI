//! ext2.rs — lecture minimale ext2 (superblock, inodes, répertoires, fichiers).

use crate::storage::ide;

const EXT2_MAGIC: u16 = 0xEF53;
const EXT2_ROOT_INO: u32 = 2;

// Superblock offsets
const SB_INODES_COUNT: usize = 0;
const SB_BLOCKS_COUNT: usize = 4;
const SB_FIRST_DATA_BLOCK: usize = 20;
const SB_LOG_BLOCK_SIZE: usize = 24;
const SB_INODES_PER_GROUP: usize = 40;
const SB_MAGIC: usize = 56;
const SB_INODE_SIZE: usize = 88;

// Inode offsets
const INO_MODE: usize = 0;
pub const INO_SIZE: usize = 4;
const INO_BLOCK: usize = 40; // i_block[0]

// Directory entry offsets
const DENT_INODE: usize = 0;
const DENT_REC_LEN: usize = 4;
const DENT_NAME_LEN: usize = 6;
const DENT_FILE_TYPE: usize = 7;
const DENT_NAME: usize = 8;

// Group descriptor offsets
const GD_INODE_TABLE: usize = 8;

pub static mut BLOCK_SIZE: u32 = 1024;
pub static mut INODE_SIZE: u32 = 128;
pub static mut INODES_PER_GROUP: u32 = 0;
pub static mut FIRST_DATA_BLOCK: u32 = 0;
pub static mut TOTAL_BLOCKS: u32 = 0;
static mut READY: bool = false;
/// Tampon partagé unique (32 Kio de statiques économisés, cf. seuil BSS).
static mut SCRATCH: [u8; 4096] = [0u8; 4096];
static mut SCRATCH2: [u8; 4096] = [0u8; 4096];

fn read_u16(buf: &[u8], off: usize) -> u16 {
    (buf[off] as u16) | ((buf[off + 1] as u16) << 8)
}

pub fn read_u32(buf: &[u8], off: usize) -> u32 {
    (buf[off] as u32) | ((buf[off + 1] as u32) << 8)
        | ((buf[off + 2] as u32) << 16) | ((buf[off + 3] as u32) << 24)
}

/// Lit un bloc (block_size octets) dans un buffer.
/// Le buffer doit être assez grand (au moins block_size).
pub unsafe fn read_block(block_num: u32, buf: &mut [u8]) -> bool {
    let bs = BLOCK_SIZE as usize;
    if buf.len() < bs {
        return false;
    }
    let sectors_per_block = bs / 512;
    let lba = block_num * sectors_per_block as u32;
    for i in 0..sectors_per_block {
        let mut sector_buf = [0u8; 512];
        if !ide::read_sector(lba + i as u32, &mut sector_buf) {
            return false;
        }
        let off = i * 512;
        buf[off..off + 512].copy_from_slice(&sector_buf);
    }
    true
}

/// Lit le superblock et initialise les paramètres.
pub unsafe fn init() -> bool {
    READY = false;
    // Superblock is at byte offset 1024
    let mut sector0 = [0u8; 512];
    let mut sector1 = [0u8; 512];
    if !ide::read_sector(0, &mut sector0) { return false; }
    if !ide::read_sector(1, &mut sector1) { return false; }

    // Superblock starts at offset 1024 = sector 2, offset 0
    // Actually, offset 1024 = sector 2 (1024/512=2)
    let mut sb_sector = [0u8; 512];
    if !ide::read_sector(2, &mut sb_sector) { return false; }

    // Superblock is at offset 0 within sector 2 (since 1024 = 2*512)
    let sb = &sb_sector;

    let magic = read_u16(sb, SB_MAGIC);
    if magic != EXT2_MAGIC {
        crate::console::print(format_args!("ext2: magic invalide 0x{:x}\\n", magic));
        return false;
    }

    let log_bs = read_u32(sb, SB_LOG_BLOCK_SIZE);
    if log_bs > 2 { return false; }
    BLOCK_SIZE = 1024 << log_bs;
    INODES_PER_GROUP = read_u32(sb, SB_INODES_PER_GROUP);
    FIRST_DATA_BLOCK = read_u32(sb, SB_FIRST_DATA_BLOCK);
    INODE_SIZE = read_u16(sb, SB_INODE_SIZE) as u32;
    if INODE_SIZE == 0 { INODE_SIZE = 128; }

    let block_size = BLOCK_SIZE;
    let inodes_per_group = INODES_PER_GROUP;
    let first_data_block = FIRST_DATA_BLOCK;
    let inode_size = INODE_SIZE;
    crate::console::print(format_args!(
        "ext2: magic=0x{:x} block_size={} inodes_per_group={} first_data_block={} inode_size={}\\n",
        magic, block_size, inodes_per_group, first_data_block, inode_size
    ));

    let inodes_count = read_u32(sb, SB_INODES_COUNT);
    let blocks_count = read_u32(sb, SB_BLOCKS_COUNT);
    TOTAL_BLOCKS = blocks_count;
    crate::console::print(format_args!(
        "ext2: inodes={} blocks={}\\n", inodes_count, blocks_count
    ));

    READY = true;
    true
}

/// Lit un inode par numéro.
pub unsafe fn read_inode(ino: u32, buf: &mut [u8]) -> bool {
    if !READY || ino == 0 || buf.len() < INODE_SIZE as usize { return false; }
    // Inode table is in group 0's group descriptor
    // Group descriptor is at block (FIRST_DATA_BLOCK + 1) for 1024-byte blocks
    // Actually, group descriptors start at block FIRST_DATA_BLOCK + 1
    let gd_block = FIRST_DATA_BLOCK + 1;
    let gd_buf: &mut [u8] = unsafe { &mut *core::ptr::addr_of_mut!(SCRATCH) };
    if !read_block(gd_block, gd_buf) { return false; }

    let inode_table_block = read_u32(&gd_buf, GD_INODE_TABLE);

    // Inode number to index (1-based)
    let idx = (ino - 1) as u64;
    let byte_offset = idx * INODE_SIZE as u64;
    let block_offset = (byte_offset / BLOCK_SIZE as u64) as u32;
    let off_in_block = (byte_offset % BLOCK_SIZE as u64) as usize;
    if off_in_block + INODE_SIZE as usize > BLOCK_SIZE as usize { return false; }

    let target_block = inode_table_block + block_offset;
    let block_buf: &mut [u8] = unsafe { &mut *core::ptr::addr_of_mut!(SCRATCH) };
    if !read_block(target_block, block_buf) { return false; }

    for i in 0..INODE_SIZE as usize {
        buf[i] = block_buf[off_in_block + i];
    }
    true
}

/// Liste les entrées d'un répertoire (inode de répertoire).
pub unsafe fn list_dir(ino: u32) {
    let mut inode_buf = [0u8; 256];
    if !read_inode(ino, &mut inode_buf) {
        crate::console::print(format_args!("ext2: impossible de lire inode {}\\n", ino));
        return;
    }

    let size = read_u32(&inode_buf, INO_SIZE) as usize;
    crate::console::print(format_args!("ext2: inode {} size={}\\n", ino, size));

    // Lire les blocs directs
    for b in 0..12usize {
        let block_num = read_u32(&inode_buf, INO_BLOCK + b * 4);
        if block_num == 0 { break; }

        let block_buf: &mut [u8] = unsafe { &mut *core::ptr::addr_of_mut!(SCRATCH) };
        if !read_block(block_num, block_buf) { continue; }

        let mut off = 0usize;
        while off < BLOCK_SIZE as usize {
            let dent_ino = read_u32(&block_buf, off + DENT_INODE);
            if dent_ino == 0 { break; }
            let rec_len = read_u16(&block_buf, off + DENT_REC_LEN) as usize;
            if rec_len == 0 { break; }
            let name_len = block_buf[off + DENT_NAME_LEN] as usize;
            let file_type = block_buf[off + DENT_FILE_TYPE];

            // Print name
            crate::console::print(format_args!("ext2:   inode={} type={} name=", dent_ino, file_type));
            for i in 0..name_len {
                let c = block_buf[off + DENT_NAME + i];
                if c >= 0x20 && c < 0x7F {
                    crate::serial::write_byte(c);
                } else {
                    crate::serial::write_byte(b'?');
                }
            }
            crate::serial::write_byte(b'\n');

            off += rec_len;
        }
    }
}

/// Lit le contenu d'un fichier (inode) dans un buffer. Retourne le nombre d'octets lus.
pub unsafe fn read_file(ino: u32, buf: &mut [u8]) -> usize {
    read_file_at(ino, 0, buf)
}

/// Lit une portion d'un fichier ext2 depuis `offset`, via les blocs directs
/// et l'indirection simple. Les blocs absents ou les E/S en erreur arrêtent
/// la lecture sans exposer de contenu non initialisé.
pub unsafe fn read_file_at(ino: u32, offset: usize, buf: &mut [u8]) -> usize {
    let mut inode_buf = [0u8; 256];
    if !read_inode(ino, &mut inode_buf) { return 0; }

    let size = read_u32(&inode_buf, INO_SIZE) as usize;
    if offset >= size || buf.is_empty() { return 0; }
    let to_read = (size - offset).min(buf.len());
    let bs = BLOCK_SIZE as usize;
    let mut total = 0usize;

    while total < to_read {
        let file_pos = offset + total;
        let logical_block = file_pos / bs;
        let block_offset = file_pos % bs;
        let block_num = if logical_block < 12 {
            read_u32(&inode_buf, INO_BLOCK + logical_block * 4)
        } else {
            let indirect = read_u32(&inode_buf, INO_BLOCK + 12 * 4);
            let entry = logical_block - 12;
            if indirect == 0 || entry >= bs / 4 { return total; }
            let ind_buf: &mut [u8] = unsafe { &mut *core::ptr::addr_of_mut!(SCRATCH2) };
            if !read_block(indirect, ind_buf) { return total; }
            read_u32(ind_buf, entry * 4)
        };
        if block_num == 0 { return total; }
        let block_buf: &mut [u8] = unsafe { &mut *core::ptr::addr_of_mut!(SCRATCH) };
        if !read_block(block_num, block_buf) { return total; }
        let chunk = (bs - block_offset).min(to_read - total);
        buf[total..total + chunk].copy_from_slice(&block_buf[block_offset..block_offset + chunk]);
        total += chunk;
    }
    total
}

/// Une entrée de répertoire ext2 décodée pour l'interface VFS.
pub struct DirectoryEntry {
    pub inode: u32,
    pub file_type: u8,
    pub name: [u8; 255],
    pub name_len: usize,
    pub next_offset: usize,
}

/// Lit la prochaine entrée de répertoire à partir de l'offset ext2.
/// Renvoie `Ok(None)` à la fin, et `-EIO`/`-ENOTDIR` pour les données
/// invalides ou une inode qui n'est pas un répertoire.
pub unsafe fn read_dir_entry(ino: u32, mut offset: usize) -> Result<Option<DirectoryEntry>, i64> {
    let mut inode = [0u8; 256];
    if !read_inode(ino, &mut inode) { return Err(-5); }
    if read_u16(&inode, INO_MODE) & 0xF000 != 0x4000 { return Err(-20); }
    let size = read_u32(&inode, INO_SIZE) as usize;
    let bs = BLOCK_SIZE as usize;
    if offset > size { return Err(-22); }

    while offset < size {
        let logical = offset / bs;
        let block_offset = offset % bs;
        let block = if logical < 12 {
            read_u32(&inode, INO_BLOCK + logical * 4)
        } else {
            let indirect = read_u32(&inode, INO_BLOCK + 12 * 4);
            let index = logical - 12;
            if indirect == 0 || index >= bs / 4 { return Err(-5); }
            let ind = unsafe { &mut *core::ptr::addr_of_mut!(SCRATCH2) };
            if !read_block(indirect, ind) { return Err(-5); }
            read_u32(ind, index * 4)
        };
        if block == 0 || block_offset + DENT_NAME > bs { return Err(-5); }
        let data = unsafe { &mut *core::ptr::addr_of_mut!(SCRATCH) };
        if !read_block(block, data) { return Err(-5); }

        let rec_len = read_u16(data, block_offset + DENT_REC_LEN) as usize;
        let name_len = data[block_offset + DENT_NAME_LEN] as usize;
        let next = offset.checked_add(rec_len).ok_or(-5i64)?;
        if rec_len < DENT_NAME
            || rec_len % 4 != 0
            || block_offset + rec_len > bs
            || next > size
            || name_len > rec_len - DENT_NAME
        {
            return Err(-5);
        }

        let entry_ino = read_u32(data, block_offset + DENT_INODE);
        if entry_ino != 0 {
            let mut name = [0u8; 255];
            name[..name_len].copy_from_slice(&data[block_offset + DENT_NAME..block_offset + DENT_NAME + name_len]);
            return Ok(Some(DirectoryEntry {
                inode: entry_ino,
                file_type: data[block_offset + DENT_FILE_TYPE],
                name,
                name_len,
                next_offset: next,
            }));
        }
        offset = next;
    }
    Ok(None)
}

/// Cherche un chemin ext2 (composants séparés par `/`). Renvoie inode,
/// taille et type de fichier; le montage courant est en lecture seule.
pub unsafe fn lookup_path(path: &[u8]) -> Option<(u32, usize, bool)> {
    if !READY { return None; }
    let mut current = EXT2_ROOT_INO;
    let mut rest = path;
    while !rest.is_empty() {
        while rest.first() == Some(&b'/') { rest = &rest[1..]; }
        if rest.is_empty() { break; }
        let end = rest.iter().position(|&b| b == b'/').unwrap_or(rest.len());
        let name = &rest[..end];
        if name.is_empty() || name == b"." { rest = &rest[end..]; continue; }
        if name == b".." {
            // Le lookup parent complet n'est pas nécessaire pour les
            // chemins initiaux; dans la racine, .. reste la racine.
            if current != EXT2_ROOT_INO { return None; }
            rest = &rest[end..];
            continue;
        }
        current = find_in_directory(current, name)?;
        rest = &rest[end..];
    }
    let mut inode = [0u8; 256];
    if !read_inode(current, &mut inode) { return None; }
    let mode = read_u16(&inode, INO_MODE);
    Some((current, read_u32(&inode, INO_SIZE) as usize, mode & 0xF000 == 0x4000))
}

unsafe fn find_in_directory(ino: u32, name: &[u8]) -> Option<u32> {
    let mut inode = [0u8; 256];
    if !read_inode(ino, &mut inode) || read_u16(&inode, INO_MODE) & 0xF000 != 0x4000 { return None; }
    let size = read_u32(&inode, INO_SIZE) as usize;
    let bs = BLOCK_SIZE as usize;
    let mut consumed = 0usize;
    while consumed < size {
        let logical = consumed / bs;
        let block = if logical < 12 {
            read_u32(&inode, INO_BLOCK + logical * 4)
        } else {
            let indirect = read_u32(&inode, INO_BLOCK + 12 * 4);
            let index = logical - 12;
            if indirect == 0 || index >= bs / 4 { return None; }
            let ind = unsafe { &mut *core::ptr::addr_of_mut!(SCRATCH2) };
            if !read_block(indirect, ind) { return None; }
            read_u32(ind, index * 4)
        };
        if block == 0 { return None; }
        let data = unsafe { &mut *core::ptr::addr_of_mut!(SCRATCH) };
        if !read_block(block, data) { return None; }
        let limit = (size - consumed).min(bs);
        let mut off = 0usize;
        while off + DENT_NAME <= limit {
            let rec_len = read_u16(data, off + DENT_REC_LEN) as usize;
            let name_len = data[off + DENT_NAME_LEN] as usize;
            if rec_len < DENT_NAME || rec_len % 4 != 0 || off + rec_len > limit || name_len > rec_len - DENT_NAME {
                return None;
            }
            let found_ino = read_u32(data, off + DENT_INODE);
            if found_ino != 0 && name_len == name.len() && &data[off + DENT_NAME..off + DENT_NAME + name_len] == name {
                return Some(found_ino);
            }
            off += rec_len;
        }
        consumed += limit;
    }
    None
}

pub fn is_ready() -> bool { unsafe { READY } }
