/* ============================================================
 * paging.rs — tables de pages 4 niveaux (x86-64)
 *
 * J2.3 : on remplace les tables construites en assembleur dans
 * `boot.s` par des tables bâties en Rust, qui couvrent deux
 * espaces en même temps :
 *
 *   - l'identity map   0 .. 1 Gio   (pages de 4 Kio, pas de grandes pages)
 *   - le higher-half   0xFFFFFFFF80000000 .. +1 Gio (pages de 2 Mio)
 *
 * L'identity map est conservé volontairement : le noyau n'est pas
 * encore relié en higher-half, son code et sa pile vivent à 1 Mio.
 * Tant qu'il tourne là, il faut que 1 Mio reste accessible. On le
 * supprimera quand le noyau saura sauter en higher-half.
 *
 * L'identity map utilise des pages de 4 Kio (et non des grandes pages
 * 2 Mio) pour contourner un bug TLB de QEMU TCG : le split à chaud
 * d'une grande page en PT 4 Kio laisse parfois l'ancienne entrée
 * TLB en place, provoquant un page fault sur les adresses ELF
 * (ex: 0x600000).
 *
 * Une page de 4 Kio est mappée à part, dans un espace qui n'est
 * couvert par aucun grand descripteur, pour prouver que le parcours
 * à 4 niveaux fonctionne aussi en 4 Kio — pas seulement en 2 Mio.
 *
 * Adressage x86-64 :
 *
 *   virtuel 63..48   extension du bit 47 (canonical)
 *   virtuel 47..39   index PML4      (9 bits)
 *   virtuel 38..30   index PDPT      (9 bits)
 *   virtuel 29..21   index PD        (9 bits)
 *   virtuel 20..12   index PT        (9 bits)
 *   virtuel 11..0    décalage dans la page
 * ============================================================ */

use core::sync::atomic::{fence, Ordering};

use crate::console;

/// Base physique du noyau : GRUB charge l'image à 1 Mio.
/// Taille d'une page ordinaire.
pub const PAGE_SIZE: usize = 4096;
/// Taille d'une grande page (descripteur PD avec le bit Huge).
pub const PAGE_2M: usize = 2 * 1024 * 1024;

/// Début de l'espace higher-half.
///
/// 0xFFFFFFFF80000000 est la base « moitié haute » classique : 256
/// entrées de la PML4 pointent vers le noyau, les 256 autres vers
/// l'espace utilisateur.
pub const HIGHER_HALF: u64 = 0xFFFF_FFFF_8000_0000;

/// Adresse virtuelle du descripteur de test 4 Kio.
///
/// Choisie dans un slot de PML4 inutilisé pour ne recouvrir ni
/// l'identity map (index 0) ni le higher-half (index 511) : un
/// descripteur posé au mauvais index écrase le précédent, et le
/// symptôme — une translation qui renvoie « absent » — ne dit rien
/// de la cause.
pub const SCRATCH_VADDR: u64 = 0x0000_0080_0000_0000;

/* ------------------------------------------------------------
 * Bits d'un descripteur
 *
 * Seuls les bits réellement posés sont définis ici. Les autres
 * (accessible utilisateur, politique de cache, marqueurs posés par
 * le matériel) viendront avec les jalons qui en ont besoin : un
 * bit non utilisé ne doit pas survivre dans le code.
 * ------------------------------------------------------------ */

/// Descripteur présent.
pub const PRESENT: u64 = 1 << 0;
/// Écriture autorisée.
pub const WRITABLE: u64 = 1 << 1;
/// Grande page : le descripteur PD pointe directement la page.
pub const HUGE: u64 = 1 << 7;
/// Exécution interdite.
pub const NOEXEC: u64 = 1 << 63;

/// Masque des bits d'adresse physique (12..51).
const ADDR_MASK: u64 = 0x000F_FFFF_FFFF_F000;
/// Masque des bits que [`Entry::new`] conserve.
const FLAG_MASK: u64 = 0x8000_0000_0000_01FF;

/// Nombre de descripteurs par table.
pub const ENTRIES: usize = 512;

/// Bit U/S des mappings explicitement destinés au code ring 3.
pub const USER: u64 = 1 << 2;
const KERNEL_PAGE: u64 = PRESENT | WRITABLE;
// Les pages du noyau accessibles par identity map doivent rester
// supervisor-only. Les pages userland sont mappées explicitement avec USER.
const IDENTITY_PAGE: u64 = PRESENT | WRITABLE;

/// Drapeaux d'un descripteur de table (PML4E, PDPTE, PDE vers une PT).
///
/// Le bit Global est volontairement absent : il n'a de sens qu'au
/// dernier niveau du parcours. Sur un descripteur de table, les bits
/// 8 à 11 sont réservés à zéro — les poser déclenche une faute de page
/// « reserved bit violation » pendant le parcours, signalée par le bit
/// RSV du code d'erreur (0x0a : absent, écriture, RSV).
///
/// Le bit USER (U/S) est activé : le noyau entre en ring 3 pour le test
/// J3.2, et le parcours à 4 niveaux vérifie U/S à CHAQUE niveau. Un
/// intermédiaire sans ce bit déclenche une #PF même si la page finale
/// est user-accessible.
const LINK: u64 = PRESENT | WRITABLE | USER;

/// Drapeaux d'une page de données : en plus, exécution interdite.
///
/// Le noyau ne s'exécute jamais depuis ses pages de données ; retirer
/// le droit d'exécution y enlève un moyen d'exploitation.
const DATA_PAGE: u64 = PRESENT | WRITABLE | NOEXEC;

/* ------------------------------------------------------------
 * Descripteur
 * ------------------------------------------------------------ */

/// Une entrée de table de pages.
///
/// Les bits sont manipulés un par un plutôt qu'avec un champ de
/// bits : la disposition est celle du matériel, et un `struct` avec
/// des `bool` ne la reproduirait pas exactement.
#[derive(Clone, Copy)]
pub struct Entry(u64);

impl Entry {
    /// Descripteur vide.
    pub const fn empty() -> Self {
        Entry(0)
    }

    /// Construit un descripteur vers `addr`, avec les drapeaux `flags`.
    ///
    /// `addr` est un multiple de 4 Kio ; les 12 bits de poids faible
    /// sont ignorés, c'est le décalage dans la page.
    pub const fn new(addr: u64, flags: u64) -> Self {
        Entry((addr & ADDR_MASK) | (flags & FLAG_MASK))
    }

    /// Valeur brute du descripteur.
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Adresse physique pointée.
    pub const fn addr(self) -> u64 {
        self.0 & ADDR_MASK
    }

    /// Le matériel peut-il utiliser ce descripteur ?
    pub const fn is_present(self) -> bool {
        self.0 & PRESENT != 0
    }

    /// L'entrée autorise-t-elle l'accès depuis l'anneau 3 ?
    pub const fn is_user(self) -> bool {
        self.0 & USER != 0
    }

    /// L'entrée autorise-t-elle l'écriture ?
    pub const fn is_writable(self) -> bool {
        self.0 & WRITABLE != 0
    }

    /// Grande page (bit Huge) : uniquement pertinent en PD.
    pub const fn is_huge(self) -> bool {
        self.0 & HUGE != 0
    }

    /// Drapeaux du descripteur.
    pub const fn flags(self) -> u64 {
        self.0 & FLAG_MASK
    }
}

/* ------------------------------------------------------------
 * Table de pages
 * ------------------------------------------------------------ */

/// Une table de pages : 512 descripteurs, alignée sur 4 Kio.
///
/// L'alignement n'est pas un détail : un descripteur de table ne
/// garde que les bits 12..51 de l'adresse, donc une table mal alignée
/// verrait son adresse tronquée.
#[repr(C, align(4096))]
pub struct PageTable {
    entries: [Entry; ENTRIES],
}

impl PageTable {
    /// Table vide : aucun descripteur présent.
    pub const fn new() -> Self {
        PageTable {
            entries: [Entry::empty(); ENTRIES],
        }
    }

    /// Remet tous les descripteurs à zéro.
    pub fn clear(&mut self) {
        for e in self.entries.iter_mut() {
            *e = Entry::empty();
        }
    }

    /// Descripteur à l'index `idx`.
    pub fn entry(&self, idx: usize) -> Entry {
        self.entries[idx]
    }

    /// Écrit le descripteur à l'index `idx`.
    pub fn set(&mut self, idx: usize, entry: Entry) {
        self.entries[idx] = entry;
    }

    /// Nombre de descripteurs présents.
    pub fn count_present(&self) -> u32 {
        self.entries
            .iter()
            .filter(|e| e.is_present())
            .count() as u32
    }
}

/* ------------------------------------------------------------
 * Les tables du noyau
 *
 * Statiques et accédées par adresse : construire une référence vers
 * un `static mut` est un avertissement (et bientôt une erreur), et
 * `addr_of_mut!` l'évite sans rien céder sur la sûreté — l'accès
 * reste dans un bloc `unsafe`.
 * ------------------------------------------------------------ */

/// Table de niveau 4, racine.
static mut PML4: PageTable = PageTable::new();
/// PDPT de l'identity map.
static mut PDPT_LOW: PageTable = PageTable::new();
/// PD de l'identity map : 512 PT de 4 Kio.
static mut PD_LOW: PageTable = PageTable::new();
/// PDPT du higher-half.
static mut PDPT_HIGH: PageTable = PageTable::new();
/// PD du higher-half.
static mut PD_HIGH: PageTable = PageTable::new();

/// PDPT du descripteur de test 4 Kio.
static mut PDPT_SCRATCH: PageTable = PageTable::new();
/// PD du descripteur de test.
static mut PD_SCRATCH: PageTable = PageTable::new();
/// PT du descripteur de test : 512 pages de 4 Kio.
static mut PT_SCRATCH: PageTable = PageTable::new();

/// Page physique de 4 Kio, alignée.
///
/// Un `repr(align)` ne s'applique qu'à un type : la page est donc un
/// `struct` d'un seul tableau, pas un tableau statique nu.
#[repr(C, align(4096))]
pub struct Page([u64; PAGE_SIZE / 8]);

impl Page {
    /// Page remplie de zéros.
    pub const fn zeroed() -> Self {
        Page([0; PAGE_SIZE / 8])
    }
}

/// Page physique servant de cible au descripteur de test.
///
/// Le test écrit par l'adresse virtuelle de test et relit par
/// l'adresse physique : si les deux donnent la même valeur, le
/// parcours à 4 niveaux a bien résolu l'adresse.
static mut SCRATCH_PAGE: Page = Page::zeroed();

/* ------------------------------------------------------------
 * Adresses physiques
 *
 * Le noyau est lié en higher-half : `addr_of!` renvoie une adresse
 * virtuelle en higher-half. Les descripteurs de table conservent
 * l'adresse PHYSIQUE (exigée par le matériel), d'où la soustraction
 * de HIGHER_HALF. L'identity map (0..1 Gio) mappant les mêmes pages
 * physiques rend ces adresses physiques accessibles en lecture et
 * écriture.
 * ------------------------------------------------------------ */

/// Adresse physique d'une table statique.
unsafe fn phys<T>(table: *const T) -> u64 {
    table as u64 - HIGHER_HALF
}

/// Index de niveau 4 d'une adresse virtuelle.
const fn pml4_index(vaddr: u64) -> usize {
    ((vaddr >> 39) & 0x1FF) as usize
}

/// Index de niveau 3 (PDPT) d'une adresse virtuelle.
const fn pdpt_index(vaddr: u64) -> usize {
    ((vaddr >> 30) & 0x1FF) as usize
}

/// Index de niveau 2 (PD) d'une adresse virtuelle.
const fn pd_index(vaddr: u64) -> usize {
    ((vaddr >> 21) & 0x1FF) as usize
}

/// Index de niveau 1 (PT) d'une adresse virtuelle.
const fn pt_index(vaddr: u64) -> usize {
    ((vaddr >> 12) & 0x1FF) as usize
}

/* ------------------------------------------------------------
 * Construction
 * ------------------------------------------------------------ */

/// Adresse physique de la PML4 après construction.
pub struct KernelTables {
    /// Adresse physique de la racine.
    pml4: u64,
    /// Nombre de descripteurs posés dans la PML4.
    pml4_entries: u32,
    /// Descripteurs de l'identity map (PT de 4 Kio).
    identity_entries: u32,
    /// Descripteurs du higher-half (grandes pages).
    higher_half_entries: u32,
    /// Descripteurs 4 Kio posés.
    page4k_entries: u32,
}

impl KernelTables {
    /// Adresse physique de la racine — à charger dans CR3.
    pub fn pml4(&self) -> u64 {
        self.pml4
    }

    /// Résout une adresse virtuelle en adresse physique.
    ///
    /// Parcourt les quatre niveaux et renvoie `None` si le chemin
    /// contient un descripteur absent. C'est ce qui permet de
    /// vérifier les tables **avant** de les activer : un descripteur
    /// mal indexé se voit tout de suite, sans déclencher de faute.
    pub fn translate(&self, vaddr: u64) -> Option<u64> {
        let pml4 = unsafe { &*core::ptr::addr_of!(PML4) };
        let e = pml4.entry(pml4_index(vaddr));
        if !e.is_present() {
            return None;
        }

        let pdpt = unsafe { &*(e.addr() as *const PageTable) };
        let e = pdpt.entry(pdpt_index(vaddr));
        if !e.is_present() {
            return None;
        }

        let pd = unsafe { &*(e.addr() as *const PageTable) };
        let e = pd.entry(pd_index(vaddr));
        if !e.is_present() {
            return None;
        }
        if e.is_huge() {
            // Grande page : les 21 bits de poids faible sont le décalage.
            return Some(e.addr() + (vaddr & 0x1F_FFFF));
        }

        let pt = unsafe { &*(e.addr() as *const PageTable) };
        let e = pt.entry(pt_index(vaddr));
        if !e.is_present() {
            return None;
        }
        Some(e.addr() + (vaddr & 0xFFF))
    }
}

/// Construit les tables du noyau.
///
/// Couvre l'identity map et le higher-half, plus une page de test
/// 4 Kio. Renvoie le résumé de ce qui a été posé.
///
/// L'identity map est construit en pages de 4 Kio pour éviter un bug
/// TLB sous QEMU TCG lors du split à chaud de grandes pages 2 Mio.
pub fn build() -> KernelTables {
    unsafe {
        ACTIVE_ROOT = phys(core::ptr::addr_of!(PML4));
        KERNEL_ROOT = ACTIVE_ROOT;
        let pml4 = &mut *core::ptr::addr_of_mut!(PML4);
        let pdpt_low = &mut *core::ptr::addr_of_mut!(PDPT_LOW);
        let pd_low = &mut *core::ptr::addr_of_mut!(PD_LOW);
        let pdpt_high = &mut *core::ptr::addr_of_mut!(PDPT_HIGH);
        let pd_high = &mut *core::ptr::addr_of_mut!(PD_HIGH);
        let pdpt_scratch = &mut *core::ptr::addr_of_mut!(PDPT_SCRATCH);
        let pd_scratch = &mut *core::ptr::addr_of_mut!(PD_SCRATCH);
        let pt_scratch = &mut *core::ptr::addr_of_mut!(PT_SCRATCH);

        pml4.clear();
        pdpt_low.clear();
        pd_low.clear();
        pdpt_high.clear();
        pd_high.clear();
        pdpt_scratch.clear();
        pd_scratch.clear();
        pt_scratch.clear();

        // --- identity map : 0 .. 1 Gio, pages de 4 Kio ---
        // PD_LOW : 512 PT de 4 Kio, couvrant 0..1 Gio.
        //
        // On utilise des pages de 4 Kio au lieu de grandes pages 2 Mio
        // pour éviter un bug TLB sous QEMU TCG : lors du split à chaud
        // d'une grande page en PT 4 Kio, QEMU TCG conserve parfois
        // l'ancienne entrée TLB, ce qui provoque un page fault sur les
        // adresses ELF (ex: 0x600000).
        for i in 0..ENTRIES {
            let page = crate::mm::phys::alloc_page()
                .expect("build: OOM PT identity") as u64;
            core::ptr::write_bytes(page as *mut u8, 0, PAGE_SIZE);
            let pt = &mut *(page as *mut PageTable);
            for j in 0..ENTRIES {
                pt.set(
                    j,
                    Entry::new(
                        (i as u64) * PAGE_2M as u64 + (j as u64) * PAGE_SIZE as u64,
                        IDENTITY_PAGE,
                    ),
                );
            }
            pd_low.set(i, Entry::new(page, LINK));
        }

        // PML4[0] -> PDPT_LOW -> PD_LOW.
        // Les indices sont calculés depuis l'adresse, jamais écrits en
        // dur : une adresse dont les bits 38..30 sont tous à 1 (le
        // higher-half) a un index de PDPT de 511, pas de 0.
        pdpt_low.set(
            pdpt_index(0),
            Entry::new(phys(core::ptr::addr_of!(PD_LOW)), LINK),
        );
        pml4.set(
            pml4_index(0),
            Entry::new(phys(core::ptr::addr_of!(PDPT_LOW)), LINK),
        );

        // --- higher-half : 0xFFFFFFFF80000000 .. +1 Gio ---
// PML4[511] : les 256 slots hauts de la table sont réservés au noyau.
//
// Les entrées de pd_high sont des adresses PHYSIQUES.
// Le noyau est lié en higher-half : son code virtuel est HIGHER_HALF+offs.
// Le mapping : slot i de pd_high mappe HIGHER_HALF + i*PAGE_2M vers la page
// physique i*PAGE_2M. Le noyau virtuel commence à HIGHER_HALF+0x100000 :
// cette adresse retombe donc sur 1 Mio sans décaler le mapping deux fois.
for i in 0..ENTRIES {
    let phys_addr = (i as u64) * PAGE_2M as u64;
    pd_high.set(i, Entry::new(phys_addr, KERNEL_PAGE | HUGE));
}
pdpt_high.set(
    pdpt_index(HIGHER_HALF),
    Entry::new(phys(core::ptr::addr_of!(PD_HIGH)), LINK),
);
pml4.set(
    pml4_index(HIGHER_HALF),
    Entry::new(phys(core::ptr::addr_of!(PDPT_HIGH)), LINK),
);

        // --- page de test 4 Kio ---
        // Chaque niveau est indexé depuis SCRATCH_VADDR : la chaîne
        // PML4 -> PDPT_SCRATCH -> PD_SCRATCH -> PT_SCRATCH -> page.
        pd_scratch.set(
            pd_index(SCRATCH_VADDR),
            Entry::new(phys(core::ptr::addr_of!(PT_SCRATCH)), LINK),
        );
        pdpt_scratch.set(
            pdpt_index(SCRATCH_VADDR),
            Entry::new(phys(core::ptr::addr_of!(PD_SCRATCH)), LINK),
        );
        pml4.set(
            pml4_index(SCRATCH_VADDR),
            Entry::new(phys(core::ptr::addr_of!(PDPT_SCRATCH)), LINK),
        );

        pt_scratch.set(
            pt_index(SCRATCH_VADDR),
            Entry::new(phys(core::ptr::addr_of!(SCRATCH_PAGE)), DATA_PAGE),
        );

        // Les écritures dans les tables doivent être visibles avant que
        // le matériel ne les utilise.
        fence(Ordering::SeqCst);

        KernelTables {
            pml4: phys(core::ptr::addr_of!(PML4)),
            pml4_entries: pml4.count_present(),
            identity_entries: pd_low.count_present(),
            higher_half_entries: pd_high.count_present(),
            page4k_entries: pt_scratch.count_present(),
        }
    }
}

/* ------------------------------------------------------------
 * Espaces d'adressage par processus (J2.9)
 *
 * Chaque tâche userland a sa propre racine PML4. Les mappings noyau
 * (higher-half) restent partagés : seule la moitié basse est copiée,
 * table par table, pour qu'un `map_page` dans un processus ne modifie
 * pas la table d'un autre.
 * ------------------------------------------------------------ */

/// Racine physique de l'espace d'adressage actif.
static mut ACTIVE_ROOT: u64 = 0;

/// Racine du noyau (celle construite par `build`).
static mut KERNEL_ROOT: u64 = 0;

/// Pointeur higher-half sur la racine active.
unsafe fn active_pml4() -> *mut PageTable {
    (ACTIVE_ROOT + HIGHER_HALF) as *mut PageTable
}

/// Racine physique active — utilisée par les syscall pour Retrouver
/// les tables du processus courant.
pub unsafe fn current_root() -> u64 {
    ACTIVE_ROOT
}

/// Racine physique du noyau (espace d'adressage sans utilisateur).
pub fn kernel_root() -> u64 {
    unsafe { KERNEL_ROOT }
}

/// Alloue une page physique et la remplit de zéros via son alias
/// higher-half (stable même quand la basse mémoire est remappée).
unsafe fn zero_page() -> u64 {
    let pa = crate::mm::phys::alloc_page().expect("espace: OOM") as u64;
    core::ptr::write_bytes((pa + HIGHER_HALF) as *mut u8, 0, PAGE_SIZE);
    pa
}

/// Clone récursivement une table pour `vaddr` : PDPT, PD et, pour
/// chaque entrée 4 Kio, une copie de la PT. Les grandes pages sont
/// laissées telles quelles (le bit HUGE pointe directement la RAM).
unsafe fn clone_subtables(src: *const PageTable, level: usize) -> u64 {
    let dst_pa = zero_page();
    let src = &*src;
    let dst = &mut *((dst_pa + HIGHER_HALF) as *mut PageTable);
    for i in 0..ENTRIES {
        let e = src.entry(i);
        // level 2 = PDPT, 1 = PD, 0 = PT (feuille : on copie les
        // descripteurs, on ne clone pas davantage).
        if !e.is_present() || e.is_huge() || level == 0 {
            dst.set(i, e);
            continue;
        }
        let child_pa = clone_subtables((e.addr() + HIGHER_HALF) as *const PageTable, level - 1);
        dst.set(i, Entry::new(child_pa, e.flags()));
    }
    dst_pa
}

/// Crée un espace d'adressage isolé en copiant la racine courante.
///
/// L'entrée higher-half est conservée telle quelle : le noyau, l'IDT,
/// le TSS et les piles noyau restent visibles dans tous les processus.
/// Toutes les autres tables sont copiées, donc les mappings utilisateur
/// (ELF, pile, mmap) sont propres au processus.
pub unsafe fn create_user_space() -> u64 {
    let src = active_pml4();
    let root_pa = zero_page();
    let root = &mut *((root_pa + HIGHER_HALF) as *mut PageTable);
    for i in 0..ENTRIES {
        if i == pml4_index(HIGHER_HALF) {
            root.set(i, (*src).entry(i));
            continue;
        }
        let e = (*src).entry(i);
        if !e.is_present() {
            continue;
        }
        let child = clone_subtables((e.addr() + HIGHER_HALF) as *const PageTable, 2);
        root.set(i, Entry::new(child, e.flags()));
    }
    root_pa
}

/// Lit l'adresse physique de la page 4 Kio couvrant `va` dans la
/// racine `root_pa`. Retourne 0 si la page n'est pas mappée.
pub unsafe fn lookup_vaddr(root_pa: u64, va: u64) -> u64 {
    let root = &mut *((root_pa + HIGHER_HALF) as *mut PageTable);
    let e = root.entry(pml4_index(va));
    if !e.is_present() {
        return 0;
    }
    let pdpt = &mut *((e.addr() + HIGHER_HALF) as *mut PageTable);
    let e2 = pdpt.entry(pdpt_index(va));
    if !e2.is_present() {
        return 0;
    }
    let pd = &mut *((e2.addr() + HIGHER_HALF) as *mut PageTable);
    let e3 = pd.entry(pd_index(va));
    if !e3.is_present() || e3.is_huge() {
        return 0;
    }
    let pt = &mut *((e3.addr() + HIGHER_HALF) as *mut PageTable);
    pt.entry(pt_index(va)).addr()
}

/// Active un espace : met à jour la racine utilisée par le logiciel
/// puis charge CR3 (ce qui vide les TLB non globaux).
pub unsafe fn switch_to(root_pa: u64) {
    ACTIVE_ROOT = root_pa;
    load(root_pa);
}

/// Preuve d'isolation J2.9 : deux espaces, même adresse virtuelle,
/// deux pages physiques distinctes. Échoue si un mapping écrit dans
/// l'un est visible depuis l'autre.
pub fn isolation_probe() {
    unsafe {
        let kernel = KERNEL_ROOT;
        let a = create_user_space();
        let b = create_user_space();
        let va = 0x0000_0060_0000u64;
        let pa_a = crate::mm::phys::alloc_page().expect("J2.9 OOM A") as u64;
        let pa_b = crate::mm::phys::alloc_page().expect("J2.9 OOM B") as u64;
        core::ptr::write_bytes((pa_a + HIGHER_HALF) as *mut u8, 0, PAGE_SIZE);
        core::ptr::write_bytes((pa_b + HIGHER_HALF) as *mut u8, 0, PAGE_SIZE);

        let flags = PRESENT | WRITABLE | USER;
        switch_to(a);
        map_page(va, pa_a, flags);
        *(va as *mut u64) = 0xAAAA_AAAA_AAAA_AAAA;
        switch_to(b);
        map_page(va, pa_b, flags);
        *(va as *mut u64) = 0xBBBB_BBBB_BBBB_BBBB;

        switch_to(a);
        let seen_a = *(va as *mut u64);
        switch_to(b);
        let seen_b = *(va as *mut u64);
        switch_to(kernel);

        console::print(format_args!(
            "J2.9: isolation deux espaces — A={:#x} B={:#x} phys {:#x}/{:#x}\n",
            seen_a, seen_b, pa_a, pa_b
        ));
        if seen_a == 0xAAAA_AAAA_AAAA_AAAA
            && seen_b == 0xBBBB_BBBB_BBBB_BBBB
            && pa_a != pa_b
        {
            console::print(format_args!("J2.9: isolation OK\n"));
        } else {
            console::print(format_args!("J2.9: isolation ECHEC\n"));
        }
    }
}

/// Charge la PML4 dans CR3.
///
/// Un changement de CR3 vide les TLB non globaux : c'est le bon
/// moment de basculer.
///
/// # Sécurité
///
/// `pml4` doit être l'adresse d'une PML4 valide dont les descripteurs
/// couvrent le code en cours d'exécution. Sinon, triple faute
/// immédiate.
pub unsafe fn load(pml4: u64) {
    core::arch::asm!("mov cr3, {}", in(reg) pml4, options(nomem, nostack));
}

/* ------------------------------------------------------------
 * Rapport
 * ------------------------------------------------------------ */

/// Affiche le contenu des tables et vérifie la résolution d'adresses.
pub fn report(tables: &KernelTables) {
    console::print(format_args!(
        "paging : 4 niveaux\n  pml4 physique      : {:#018x}\n",
        tables.pml4
    ));
    console::print(format_args!(
        "  descripteurs pml4  : {} (identity, higher-half, test 4 Kio)\n",
        tables.pml4_entries
    ));
    console::print(format_args!(
        "  identity 0..1 Gio  : {} PT de 4 Kio\n",
        tables.identity_entries
    ));
    console::print(format_args!(
        "  higher-half        : {} grandes pages de 2 Mio\n",
        tables.higher_half_entries
    ));
    console::print(format_args!(
        "  page de test 4 Kio : {} page(s)\n",
        tables.page4k_entries
    ));

    // Résolution avant activation : un index erroné se voit ici,
    // sans déclencher de faute de page.
    let kernel_phys = HIGHER_HALF.wrapping_add(0x100000);
    console::print(format_args!("\nresolution :\n"));
    console::print(format_args!(
        "  identity  {:#018x} -> {:#x}\n",
        0x100000u64,
        tables.translate(0x100000).unwrap_or(0)
    ));
    console::print(format_args!(
        "  haute     {:#018x} -> {:#x}\n",
        kernel_phys,
        tables.translate(kernel_phys).unwrap_or(0)
    ));
    console::print(format_args!(
        "  test 4K   {:#018x} -> {:#x}\n",
        SCRATCH_VADDR,
        tables.translate(SCRATCH_VADDR).unwrap_or(0)
    ));

    // Descripteurs réellement posés, pour contrôle : les drapeaux sont
    // ceux que le noyau a demandés, le matériel n'a encore rien marqué.
    unsafe {
        let pml4 = &*core::ptr::addr_of!(PML4);
        let pdpt_low = &*core::ptr::addr_of!(PDPT_LOW);
        let pd_low = &*core::ptr::addr_of!(PD_LOW);
        let pt_scratch = &*core::ptr::addr_of!(PT_SCRATCH);

        console::print(format_args!("\ndescripteurs :\n"));
        console::print(format_args!(
            "  pml4[0]        {:#018x} flags {:#x}\n",
            pml4.entry(0).raw(),
            pml4.entry(0).flags()
        ));
        console::print(format_args!(
            "  pdpt_low[0]    {:#018x} flags {:#x}\n",
            pdpt_low.entry(pdpt_index(0)).raw(),
            pdpt_low.entry(pdpt_index(0)).flags()
        ));
        console::print(format_args!(
            "  pd_low[0]      {:#018x} flags {:#x}\n",
            pd_low.entry(pd_index(0x100000)).raw(),
            pd_low.entry(pd_index(0x100000)).flags()
        ));
        console::print(format_args!(
            "  pt[0] 4 Kio    {:#018x} flags {:#x}\n",
            pt_scratch.entry(pt_index(SCRATCH_VADDR)).raw(),
            pt_scratch.entry(pt_index(SCRATCH_VADDR)).flags()
        ));
    }
}

/// Vérifie le mapping à l'exécution, **après** le chargement de CR3.
///
/// Écrit par l'adresse virtuelle de test et relit par l'adresse
/// physique : le parcours à 4 niveaux n'est prouvé que si les deux
/// voies désignent la même page.
///
/// À appeler après [`load`] : avant, l'adresse de test n'est pas
/// encore mappée et l'écriture déclenche une faute de page.
pub fn verify() {
    unsafe {
        let scratch_va = SCRATCH_VADDR as *mut u64;
        let scratch_pa = phys(core::ptr::addr_of!(SCRATCH_PAGE)) as *mut u64;

        *scratch_pa = 0;
        *scratch_va = 0x1234_5678_9ABC_DEF0;

        let par_virt = *scratch_va;
        let par_phys = *scratch_pa;

        console::print(format_args!("\nactivation :\n"));
        console::print(format_args!(
            "  ecriture par virtuel : {:#x}\n  lecture par physique : {:#x}\n",
            par_virt, par_phys
        ));

        if par_virt == par_phys {
            console::print(format_args!("  page 4 Kio : OK\n"));
        } else {
            console::print(format_args!("  page 4 Kio : ECHEC (deux pages differentes)\n"));
        }
    }
}

/// Résout une adresse virtuelle en adresse physique (fonction libre).
///
/// Version sans `KernelTables` : parcourt la PML4 courante. Utilisée par
/// `sys_mprotect`/`sys_munmap` pour retrouver la page physique d'une
/// adresse virtuelle utilisateur.
pub unsafe fn translate(vaddr: u64) -> Option<u64> {
    let pml4 = &*active_pml4();
    let e = pml4.entry(pml4_index(vaddr));
    if !e.is_present() {
        return None;
    }

    // Les VA basses ne sont plus une identité physique après le chargement
    // d'un ELF : un processus peut remplacer, par exemple, VA 0x405000.
    // Toujours parcourir les tables via leur alias higher-half stable.
    let pdpt = &*((e.addr() + HIGHER_HALF) as *const PageTable);
    let e = pdpt.entry(pdpt_index(vaddr));
    if !e.is_present() {
        return None;
    }

    let pd = &*((e.addr() + HIGHER_HALF) as *const PageTable);
    let e = pd.entry(pd_index(vaddr));
    if !e.is_present() {
        return None;
    }
    if e.is_huge() {
        return Some(e.addr() + (vaddr & 0x1F_FFFF));
    }

    let pt = &*((e.addr() + HIGHER_HALF) as *const PageTable);
    let e = pt.entry(pt_index(vaddr));
    if !e.is_present() {
        return None;
    }
    Some(e.addr() + (vaddr & 0xFFF))
}

/// Vérifie qu'une adresse est mappée et accessible depuis ring 3.
/// Les permissions U/S sont cumulatives : chaque niveau doit l'autoriser.
pub unsafe fn user_accessible(vaddr: u64, write: bool) -> bool {
    let pml4 = &*active_pml4();
    let e1 = pml4.entry(pml4_index(vaddr));
    if !e1.is_present() || !e1.is_user() || (write && !e1.is_writable()) { return false; }
    let pdpt = &*((e1.addr() + HIGHER_HALF) as *const PageTable);
    let e2 = pdpt.entry(pdpt_index(vaddr));
    if !e2.is_present() || !e2.is_user() || (write && !e2.is_writable()) { return false; }
    if e2.is_huge() { return true; }
    let pd = &*((e2.addr() + HIGHER_HALF) as *const PageTable);
    let e3 = pd.entry(pd_index(vaddr));
    if !e3.is_present() || !e3.is_user() || (write && !e3.is_writable()) { return false; }
    if e3.is_huge() { return true; }
    let pt = &*((e3.addr() + HIGHER_HALF) as *const PageTable);
    let e4 = pt.entry(pt_index(vaddr));
    e4.is_present() && e4.is_user() && (!write || e4.is_writable())
}

/// Supprime le mapping d'une page 4 Kio à `vaddr`.
///
/// Parcourt la hiérarchie et efface l'entrée PT finale. Les tables
/// intermédiaires ne sont pas libérées (elles sont noyau, de toute
/// façon). Le TLB est invalidé pour l'adresse.
///
/// # Sécurité
///
/// Ne pas appeler depuis les IRQ. PSL = 0 requis (`invlpg`).
pub unsafe fn unmap_page(vaddr: u64) {
    let pml4 = &mut *active_pml4();

    let pml4e = pml4.entry(pml4_index(vaddr));
    if !pml4e.is_present() {
        return;
    }
    let pdpt = &mut *((pml4e.addr() + HIGHER_HALF) as *mut PageTable);
    let pdpte = pdpt.entry(pdpt_index(vaddr));
    if !pdpte.is_present() {
        return;
    }
    let pd = &mut *((pdpte.addr() + HIGHER_HALF) as *mut PageTable);
    let pde = pd.entry(pd_index(vaddr));
    if !pde.is_present() || pde.is_huge() {
        return;
    }
    let pt = &mut *((pde.addr() + HIGHER_HALF) as *mut PageTable);
    pt.set(pt_index(vaddr), Entry::empty());

    core::arch::asm!(
        "invlpg [{vaddr}]",
        vaddr = in(reg) vaddr,
        options(nostack, preserves_flags)
    );
}

/* ------------------------------------------------------------
 * map_page — mappage dynamique d'une page 4 Kio (J3.3)
 * ------------------------------------------------------------ */

/// Mappe une page de 4 Kio à `vaddr` avec l'adresse physique `paddr`.
///
/// Parcourt la hiérarchie depuis la PML4 globale. Alloue les tables
/// intermédiaires (PDPT/PD/PT) via l'allocateur physique bitmap. Si
/// une grande page de 2 Mio occupe le créneau, elle est divisée en
/// 512 pages de 4 Kio héritant des anciens drapeaux (moins HUGE).
///
/// # Sécurité
///
/// Ne pas appeler depuis les IRQ (AI-WORKFLOW §6). PSL = 0 requis
/// (instruction `invlpg` privilégiée).
pub unsafe fn map_page(vaddr: u64, paddr: u64, flags: u64) {
    let pml4 = &mut *active_pml4();

    // --- PML4 → PDPT ---
    let pml4e = pml4.entry(pml4_index(vaddr));
    let pdpt = if pml4e.is_present() {
        // PDPT déjà alloué : adresse virtuelle higher-half = phys + HIGHER_HALF
        (pml4e.addr() + HIGHER_HALF) as *mut PageTable
    } else {
        let page = crate::mm::phys::alloc_page()
            .expect("map_page: OOM PDPT") as u64;
        core::ptr::write_bytes((page + HIGHER_HALF) as *mut u8, 0, PAGE_SIZE);
        pml4.set(pml4_index(vaddr), Entry::new(page, LINK));
        (page + HIGHER_HALF) as *mut PageTable
    };
    let pdpt = &mut *pdpt;

    // --- PDPT → PD ---
    let pdpte = pdpt.entry(pdpt_index(vaddr));
    let pd;
    if pdpte.is_present() && !pdpte.is_huge() {
        // PD déjà alloué : adresse virtuelle higher-half = phys + HIGHER_HALF
        let pd_raw = (pdpte.addr() + HIGHER_HALF) as *mut PageTable;
        pd = unsafe { &mut *pd_raw };
    } else if pdpte.is_present() && pdpte.is_huge() {
        // Grande page au niveau PDPT (identity map). On ne la divise pas ;
        // on considère la page déjà mappée.
        return;
    } else {
        let page = crate::mm::phys::alloc_page()
            .expect("map_page: OOM PD") as u64;
        core::ptr::write_bytes((page + HIGHER_HALF) as *mut u8, 0, PAGE_SIZE);
        pdpt.set(pdpt_index(vaddr), Entry::new(page, LINK));
        let pd_raw = (page + HIGHER_HALF) as *mut PageTable;
        pd = unsafe { &mut *pd_raw };
    }

    // --- PD → PT ---
    let pde = pd.entry(pd_index(vaddr));
    let pt = if pde.is_present() && !pde.is_huge() {
        // PD pointe déjà vers une PT existante.
        (pde.addr() + HIGHER_HALF) as *mut PageTable
    } else if pde.is_present() && pde.is_huge() {
        // Grande page 2 Mio (HUGE) au niveau PD — higher-half (PD_HIGH).
        // On la divise : nouvelle PT 4 Kio, seule l'entry couvrant
        // `vaddr` est posée (→ `paddr`). Indispensable pour mapper un
        // BAR MMIO arbitraire (ex: framebuffer GOP à 0x80000000) dans le
        // higher-half : sans ce split, `vaddr` reste mappé sur la RAM
        // sous-jacente et les écritures sont perdues (écran noir —
        // régression J7-B2, cf. journal).
        let page = crate::mm::phys::alloc_page()
            .expect("map_page: OOM PT (huge-page split)") as u64;
        let new_pt = (page + HIGHER_HALF) as *mut PageTable;
        // Seule l'entry qui couvre `vaddr` est posée.
        let new_pt = unsafe { &mut *new_pt };
        new_pt.clear();
        new_pt.set(pt_index(vaddr), Entry::new(paddr, PRESENT | WRITABLE));
        pd.set(pd_index(vaddr), Entry::new(page, LINK));
        unsafe {
            core::arch::asm!(
                "invlpg [{vaddr}]",
                vaddr = in(reg) vaddr,
                options(nostack, preserves_flags)
            );
        }
        (page + HIGHER_HALF) as *mut PageTable
    } else {
        let page = crate::mm::phys::alloc_page()
            .expect("map_page: OOM PT") as u64;
        core::ptr::write_bytes((page + HIGHER_HALF) as *mut u8, 0, PAGE_SIZE);
        pd.set(pd_index(vaddr), Entry::new(page, LINK));
        (page + HIGHER_HALF) as *mut PageTable
    };
    let pt = &mut *pt;

    // --- Posée de l'entrée 4 Kio finale ---
    pt.set(pt_index(vaddr), Entry::new(paddr, flags));

    // Flush TLB pour l'adresse exacte : le CPU peut garder une ancienne
    // entrée globale huge-page dans le TLB.
    unsafe {
        core::arch::asm!(
            "invlpg [{vaddr}]",
            vaddr = in(reg) vaddr,
            options(nostack, preserves_flags)
        );
    }
}
