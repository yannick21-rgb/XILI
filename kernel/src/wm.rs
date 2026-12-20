//! Wm — Window Manager (mini-compositor) — J7.4+
//!
//! Rend les fenêtres dans l'ordre de profondeur (z-order), mélange
//! le contenu de chaque fenêtre dans le framebuffer, gère la sélection
//! du bouton souris (cliquer sur une fenêtre), la focalisation et le
//! curseur logiciel.
//!
//! Design :
//! - Une fenêtre est une région (x, y, w, h) + un buffer de surface
//!   alloué dans le slab noyau.
//! - Les moteurs composent la fenêtre (fond + bordure + titre),
//!   puis copient le contenu vers le framebuffer.
//! - Le curseur est tracé sur le framebuffer (de façon à ne pas
//!   recouvrir une fenêtre).
//! - Les événements clavier/souris sont routés vers la fenêtre active
//!   (celle sur laquelle pointe la souris).
//!
//! API publique (déclarent `unsafe` car utilisée par IRQ / allocateurs) :
//!   unsafe { wm::init(screen_w, screen_h) }
//!   unsafe { wm::create_window(title, x, y, w, h, color) -> i32 }
//!   unsafe { wm::destroy_window(id) -> bool }
//!   unsafe { wm::focus_window(id) -> bool }
//!   unsafe { wm::mouse_move(x, y, buttons) -> bool }
//!   unsafe { wm::key_event(scancode, pressed) -> bool }
//!   unsafe { wm::paint() }
//!   unsafe { wm::poll() }

use crate::console;
use crate::fb;
use crate::input::evdev;
use crate::mm::slab;

/// Nombre maximal de fenêtres concurrentes (couches / z-order).
pub const MAX_WINDOWS: usize = 8;

#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Window {
    id: u32,        // identifiant du noyau (1..MAX_WINDOWS)
    x: i32,         // coordonnée x du coin supérieur gauche (pixels)
    y: i32,         // coordonnée y du coin supérieur gauche (pixels)
    w: i32,         // largeur en pixels
    h: i32,         // hauteur en pixels
    title: [u8; 32], // intitulé affiché dans la barre de titre
    focus: bool,    // fenêtre active (clavier redirigé ici)
    dirty: bool,    // surface modifiée, à relire
    surface: *mut u32, // tampon de rendu (w*h pixels)
    surf_w: i32,    // taille de la surface installée
    surf_h: i32,
    // Provenance de la surface : slab (petite) ou pages contiguës (grande).
    surf_pages: bool,
    surf_phys: usize,
    surf_npages: usize,
    color: u32,     // couleur de fond de la fenêtre
    z: u32,         // ordre de frappe (plus le z est grand, plus haut)
    created: bool,
}
/// Liste ordonnée des fenêtres (par z-order croissant). Toujours triée
/// après un changement de z (pour éviter un `sort` coûteux chaque frame).
static mut WM_WINDOWS: [Option<Window>; MAX_WINDOWS] = [const { None }; MAX_WINDOWS];
static mut WM_COUNT: usize = 0;
static mut WM_NEXT_ID: u32 = 1;
static mut WM_FOCUSED: i32 = -1; // id de la fenêtre active (-1 = aucune)
static mut WM_HAS_PAINTED: bool = false;
static mut TITLE_PRINTED: [bool; MAX_WINDOWS] = [false; MAX_WINDOWS];
static mut DRAGGING: bool = false;
static mut DRAG_WIN: i32 = -1;
static mut DRAG_OX: i32 = 0;
static mut DRAG_OY: i32 = 0;
static mut DRAG_LX: i32 = 0;
static mut DRAG_LY: i32 = 0;

// ---------------- Allocation des surfaces ----------------
/// Taille d'une page (identique au physical allocator).
const SURFACE_PAGE: usize = 4096;

/// Alloue un tampon de rendu de `bytes` octets.
///
/// Petit : slab (contigu, rapide). Grand (plus d'un bloc slab) :
/// pages physiques contiguës en bas mémoire (identity map), via
/// `phys::alloc_contiguous`. Ne bloque jamais : si la mémoire manque,
/// retourne un pointeur nul (l'appelant échoue proprement).
unsafe fn alloc_surface(bytes: usize) -> (*mut u8, bool, usize, usize) {
    // Le slab ne fait que des blocs d'au plus une page. Au-delà, on
    // passe DIRECTEMENT aux pages contiguës : sinon slab::kmalloc
    // s'engouffre dans les pages une par une (refill) avant d'échouer,
    // ce qui consomme toute la mémoire et bloque la création.
    if bytes <= SURFACE_PAGE {
        let p = slab::kmalloc(bytes);
        if !p.is_null() {
            return (p, false, 0, 0);
        }
    }
    let npages = (bytes + SURFACE_PAGE - 1) / SURFACE_PAGE;
    if let Some(base) = unsafe { crate::mm::phys::alloc_contiguous(npages) } {
        return (base as *mut u8, true, base, npages);
    }
    (core::ptr::null_mut(), false, 0, 0)
}

/// Libère un tampon rendu par [`alloc_surface`].
unsafe fn free_surface(ptr: *mut u8, is_pages: bool, phys: usize, npages: usize) {
    if ptr.is_null() {
        return;
    }
    if is_pages {
        unsafe { crate::mm::phys::free_contiguous(phys, npages) };
    } else {
        slab::kfree(ptr);
    }
}

// ---------------- Gestion des fenêtres ----------------

/// Initialise le gestionnaire et retourne faux en cas d'échec.
/// À appeler une fois, après `fb::init()` (et après `cursor_init()`).
pub unsafe fn init(_screen_w: u32, _screen_h: u32) {
    // Aucun événement n'est actuellement en cours.
}

/// Crée une fenêtre et retourne son identifiant (i32 > 0),
/// ou -1 si la création a échoué.
pub unsafe fn create_window(
    title: &[u8],
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color: u32,
) -> i32 {
    // Vérifier les limites
    if WM_COUNT >= MAX_WINDOWS {
        console::print(format_args!(
            "wm: impossible de créer la fenêtre '{}' (max {}).\n",
            core::str::from_utf8(title).unwrap_or("?"),
            MAX_WINDOWS
        ));
        return -1;
    }
    if w <= 0 || h <= 0 || x < 0 || y < 0 {
        console::print(
            format_args!(
                "wm: fenêtre invalide ({}, {}, {}x{}).\n",
                x, y, w, h
            ),
        );
        return -1;
    }
    if x + w > fb::width() as i32 || y + h > fb::height() as i32 {
        console::print(format_args!(
            "wm: fenêtre dépassant les limites ({}, {}, {}x{}).\n",
            x + w, y + h, fb::width(), fb::height()
        ));
        return -1;
    }

    let id = WM_NEXT_ID;
    // Allouer la surface (w*h pixels, RGBA 32bpp) : slab si petit,
    // pages contiguës si grande (multi-page, sans blocage).
    let surf_bytes = ((w * h) as usize) * core::mem::size_of::<u32>();
    let (surf, surf_pages, surf_phys, surf_npages) = unsafe { alloc_surface(surf_bytes) };
    if surf.is_null() {
        console::print(format_args!(
            "wm: allocation surface {} octets échouée pour '{}'\n",
            surf_bytes,
            core::str::from_utf8(title).unwrap_or("?")
        ));
        return -1;
    }
    // Initialiser la surface (couleur de fond)
    unsafe {
        core::ptr::write_bytes(surf as *mut u8, 0, surf_bytes);
    }

    let mut win = Window {
        id,
        x,
        y,
        w,
        h,
        title: [0; 32],
        focus: false,
        dirty: true,
        surface: surf as *mut u32,
        surf_w: w,
        surf_h: h,
        surf_pages,
        surf_phys,
        surf_npages,
        color,
        z: WM_COUNT as u32, // premier arrivant, dernier en haut
        created: true,
    };
    // Copier le titre
    let len = title.len().min(31);
    if len > 0 {
        win.title[..len].copy_from_slice(&title[..len]);
    }

    // Insérer, trier par z
    WM_WINDOWS[WM_COUNT] = Some(win);
    WM_COUNT += 1;
    WM_NEXT_ID += 1;

    // La fenêtre entre dans la hiérarchie
    WM_HAS_PAINTED = false;

    let window_count = WM_COUNT;
    console::print(format_args!(
        "wm: fenêtre '{}' id={} x={} y={} {}x{} z={}\n",
        core::str::from_utf8(title).unwrap_or("?"),
        id, x, y, w, h, window_count
    ));

    id as i32
}

/// Détruit la fenêtre `id` et retourne vrai si elle a été détruite.
pub unsafe fn destroy_window(id: i32) -> bool {
    // Trouver l'index
    let mut idx = None;
    let mut i = 0;
    while i < WM_COUNT {
        if let Some(ref w) = WM_WINDOWS[i] {
            if w.id == id as u32 {
                idx = Some(i);
                break;
            }
        }
        i += 1;
    }
    if let Some(i) = idx {
        // Libérer la surface
        if let Some(w) = &WM_WINDOWS[i] {
            if !w.surface.is_null() {
                unsafe {
                    free_surface(
                        w.surface as *mut u8,
                        w.surf_pages,
                        w.surf_phys,
                        w.surf_npages,
                    );
                }
            }
        }
        // Marquer comme None
        WM_WINDOWS[i] = None;
        // Re-compter et compacter la liste
        let mut new_count = 0;
        let mut j = 0;
        while j < MAX_WINDOWS {
            if WM_WINDOWS[j].is_some() {
                if j != i {
                    WM_WINDOWS[new_count] = WM_WINDOWS[j];
                }
                new_count += 1;
            }
            j += 1;
        }
        WM_COUNT = new_count;
        WM_HAS_PAINTED = false;
        console::print(format_args!("wm: fenêtre id={} détruite\n", id));
        true
    } else {
        console::print(format_args!("wm: fenêtre id={} inconnue\n", id));
        false
    }
}

/// Donne la focalisation à la fenêtre `id`.
pub unsafe fn focus_window(id: i32) -> bool {
    let mut found = false;
    let mut i = 0;
    while i < WM_COUNT {
        if let Some(ref w) = WM_WINDOWS[i] {
            if w.id == id as u32 {
                found = true;
                break;
            }
        }
        i += 1;
    }
    if found {
        WM_FOCUSED = id;
        WM_HAS_PAINTED = false;
        console::print(format_args!("wm: focus → id={}\n", id));
        true
    } else {
        console::print(format_args!("wm: fenêtre id={} inconnue (focus)\n", id));
        false
    }
}

/// Dessine du texte dans la surface d'une fenêtre (via /dev/wm op 0x06).
pub unsafe fn draw_text(id: i32, x: i32, y: i32, text: &[u8], color: u32) -> bool {
    let mut idx = None;
    let mut i = 0;
    while i < WM_COUNT {
        if let Some(ref win) = WM_WINDOWS[i] {
            if win.id == id as u32 { idx = Some(i); break; }
        }
        i += 1;
    }
    let idx = match idx {
        Some(v) => v,
        None => { console::print(format_args!("wm: draw_text id={} inconnue\n", id)); return false; }
    };
    let win = match WM_WINDOWS[idx] {
        Some(ref mut w) => w,
        None => return false,
    };
    let s = core::str::from_utf8(text).unwrap_or("");
    draw_text_surf(win.surface, win.w as usize, x, y, s, color);
    win.dirty = true;
    paint();
    true
}

/// Remplit une région de la surface d'une fenêtre avec `color`.
/// Les coordonnées sont relatives à la fenêtre. Retourne faux si la
/// fenêtre n'existe pas ou si la région dépasse sa surface.
pub unsafe fn draw_fill(id: i32, x: i32, y: i32, w: i32, h: i32, color: u32) -> bool {
    let mut idx = None;
    let mut i = 0;
    while i < WM_COUNT {
        if let Some(ref win) = WM_WINDOWS[i] {
            if win.id == id as u32 {
                idx = Some(i);
                break;
            }
        }
        i += 1;
    }
    let idx = match idx {
        Some(v) => v,
        None => {
            console::print(format_args!("wm: draw_fill id={} inconnue\n", id));
            return false;
        }
    };

    {
        let win = match WM_WINDOWS[idx] {
            Some(ref mut win) => win,
            None => return false,
        };
        if x < 0 || y < 0 || w <= 0 || h <= 0 || x + w > win.w || y + h > win.h {
            console::print(format_args!(
                "wm: draw_fill id={} region invalide ({} {} {}x{})\n",
                id, x, y, w, h
            ));
            return false;
        }
        let surface = win.surface;
        if surface.is_null() {
            return false;
        }
        let stride = win.w as usize;
        for row in y as usize..(y + h) as usize {
            let dst = surface.add(row * stride + x as usize);
            for col in 0..w as usize {
                core::ptr::write_volatile(dst.add(col), color);
            }
        }
        win.dirty = true;
    }

    console::print(format_args!(
        "wm: DRAW_FILL id={} x={} y={} {}x{} color=0x{:08x}\n",
        id, x, y, w, h, color
    ));
    paint();
    true
}

// Police 5x7 embedis (ASCII 32..126, minuscules -> majuscules).
// 5 colonnes x 7 lignes, bit 0 = ligne 0, 1 pixel = 1 bit.
const FONT_5X7: [[u8; 5]; 128] = [
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,0,0,0],
    [0,0,95,0,0],
    [0,3,0,3,0],
    [10,31,10,31,10],
    [10,10,31,10,10],
    [35,19,8,36,35],
    [26,37,90,37,26],
    [0,0,7,0,0],
    [62,65,34,0,0],
    [0,0,34,65,28],
    [10,28,10,28,10],
    [20,20,62,20,20],
    [0,64,48,0,0],
    [8,8,8,8,8],
    [0,0,96,0,0],
    [96,16,8,4,3],
    [62,81,73,69,62],
    [0,66,127,64,0],
    [66,97,81,73,70],
    [33,65,69,79,49],
    [24,20,18,127,16],
    [39,69,69,69,57],
    [62,69,69,69,56],
    [1,113,9,5,3],
    [54,73,73,73,54],
    [6,73,73,41,30],
    [0,0,54,0,0],
    [0,64,54,0,0],
    [8,20,34,65,0],
    [20,20,20,20,20],
    [0,20,34,65,8],
    [2,1,81,9,6],
    [0,0,0,0,0],
    [126,9,9,9,126],
    [127,73,73,73,54],
    [62,65,65,65,34],
    [127,65,65,65,62],
    [127,73,73,73,65],
    [127,9,9,9,1],
    [62,65,73,73,58],
    [127,8,8,8,127],
    [0,65,127,65,0],
    [32,64,65,63,0],
    [127,8,20,34,65],
    [127,64,64,64,64],
    [127,2,12,2,127],
    [127,2,4,8,127],
    [62,65,65,65,62],
    [127,9,9,9,6],
    [62,65,81,33,94],
    [127,9,25,41,70],
    [70,73,73,73,49],
    [1,1,127,1,1],
    [63,64,64,64,63],
    [31,32,64,32,31],
    [127,32,24,32,127],
    [99,20,8,20,99],
    [3,4,120,4,3],
    [97,81,73,69,67],
    [0,65,127,65,0],
    [99,16,8,4,0],
    [0,65,127,65,0],
    [2,1,30,1,2],
    [64,64,64,64,64],
    [0,0,3,0,0],
    [32,84,92,84,48],
    [127,68,68,68,56],
    [56,68,68,68,32],
    [56,68,68,68,127],
    [56,84,84,84,24],
    [124,10,9,11,0],
    [12,82,82,82,44],
    [127,4,4,4,120],
    [0,68,125,64,0],
    [32,64,68,61,0],
    [127,8,20,32,64],
    [0,65,127,64,0],
    [124,0,28,0,124],
    [124,4,4,4,120],
    [56,68,68,68,56],
    [126,10,10,10,4],
    [4,10,10,10,126],
    [124,8,4,0,0],
    [72,84,84,84,36],
    [31,36,68,100,24],
    [60,64,96,0,124],
    [28,32,64,32,28],
    [60,64,48,64,60],
    [68,40,16,40,68],
    [14,80,80,80,46],
    [68,100,84,76,68],
    [34,93,34,0,0],
    [0,0,127,0,0],
    [0,28,34,65,0],
    [8,0,8,16,8],
    [0,0,0,0,0],
];

/// Dessine du texte (police 5x7, minuscules -> majuscules) dans le framebuffer.
unsafe fn draw_text_fb(x: i32, y: i32, text: &str, color: u32) {
    if !fb::is_ready() {
        return;
    }
    let screen_w = fb::width() as i32;
    let screen_h = fb::height() as i32;
    let fb_virt = fb::base_virt() as *mut u32;
    let mut cx = x;
    for b in text.bytes() {
        let c = if b >= b'a' && b <= b'z' { b - 32 } else { b };
        // La table s'arrête à 127 : un octet UTF-8 (titre « Paramètres »)
        // ferait sortir le noyau du tableau. Repli sur '?'.
        let glyph = FONT_5X7[if (c as usize) < 128 { c as usize } else { b'?' as usize }];
        for col in 0..5 {
            let bx = cx + col as i32;
            if bx < 0 || bx >= screen_w {
                continue;
            }
            for row in 0..7 {
                let by = y + row as i32;
                if by < 0 || by >= screen_h {
                    continue;
                }
                if glyph[col] & (1 << row) != 0 {
                    unsafe {
                        *fb_virt.add((by as usize) * screen_w as usize + bx as usize) = color;
                    }
                }
            }
        }
        cx += 6;
    }
}

/// Dessine du texte dans une surface de fenêtre (stride = largeur en pixels).
/// Utilisé pour les libellés d'icônes / contenu d'app.
unsafe fn draw_text_surf(surface: *mut u32, stride: usize, x: i32, y: i32, text: &str, color: u32) {
    let mut cx = x;
    for b in text.bytes() {
        let c = if b >= b'a' && b <= b'z' { b - 32 } else { b };
        let glyph = FONT_5X7[c as usize];
        for col in 0..5 {
            for row in 0..7 {
                if glyph[col] & (1 << row) != 0 {
                    let px = cx + col as i32;
                    let py = y + row as i32;
                    if px >= 0 && py >= 0 {
                        unsafe {
                            *surface.add((py as usize) * stride + px as usize) = color;
                        }
                    }
                }
            }
        }
        cx += 6;
    }
}

// ---------------- Rendu ----------------

fn sort_windows_by_z() {
    let mut i = 0;
    unsafe {
        while i < WM_COUNT {
            let mut swapped = false;
            let mut j = i + 1;
            while j < WM_COUNT {
                let mut a_z = 0u32;
                let mut b_z = 0u32;
                if let Some(ref a) = WM_WINDOWS[i] {
                    a_z = a.z;
                }
                if let Some(ref b) = WM_WINDOWS[j] {
                    b_z = b.z;
                }
                if a_z > b_z {
                    let tmp = WM_WINDOWS[i];
                    WM_WINDOWS[i] = WM_WINDOWS[j];
                    WM_WINDOWS[j] = tmp;
                    swapped = true;
                }
                j += 1;
            }
            if !swapped {
                break;
            }
            i += 1;
        }
    }
}

// ---------------- Barre haute (DESIGN.md §10.1) ----------------
//
// Une seule barre en haut : menu à gauche, tâches au centre, thème +
// horloge à droite. Pas de dock, pas de panneau latéral — tranché le
// 2026-10-28 (« maximise l'espace vertical, tient sur 1280×800 »).
// Les indicateurs système (volume/Wi-Fi/batterie, §10.7) viendront
// avec le popover de réglages (P3).

/// Hauteur de la barre (jeton maquette `--barre-h` : 36 px).
const BAR_H: i32 = 36;
/// Marge horizontale de la barre (jeton `--sp-2` : 8 px).
const BAR_PAD: i32 = 8;
/// Largeur max des puces de tâches (`.barre-taches` : max-width 520 px).
const BAR_TACHES_MAX: i32 = 520;
/// Géométrie d'une puce (hauteur `hit - 4`, bordure 1 px, padding 10).
const BAR_CHIP_H: i32 = 28;
const BAR_CHIP_Y: i32 = (BAR_H - BAR_CHIP_H) / 2;
const BAR_CHIP_PAD: i32 = 10;
const BAR_CHIP_GAP: i32 = 4;
/// Texte 5x7 centré verticaalement dans la barre.
const BAR_TEXT_Y: i32 = (BAR_H - 7) / 2;
/// Emblème de la barre (§4.5.1 : 24 px, taille minimale validée).
const EMBLEM_SIZE: usize = 24;

static EMBLEM_RGB: [u8; EMBLEM_SIZE * EMBLEM_SIZE * 3] = *include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../assets/logo/xili-embleme.rgb"
));

/// Thème courant : sombre par défaut (§4, « un système calme se regarde
/// plus souvent le soir »). La bascule est dans la barre ; les jetons des
/// fenêtres basculeront en P5.
static mut THEME_LIGHT: bool = false;
/// La barre a été dessinée au moins une fois (le tic d'horloge s'y fie).
static mut BAR_DRAWN: bool = false;
/// Puces de tâches : (id, x0, x1) mises à jour à chaque dessin de barre.
static mut BAR_CHIPS: [(u32, i32, i32); MAX_WINDOWS] = [(0, 0, 0); MAX_WINDOWS];
static mut BAR_CHIP_COUNT: usize = 0;
/// Zone de la bascule de thème (test de clic).
static mut BAR_THEME_X0: i32 = 0;
static mut BAR_THEME_X1: i32 = 0;
/// Cadence de lecture du RTC (handler timer 100 Hz : 10 ticks = 100 ms).
static mut CLOCK_TICK: u32 = 0;
static mut CLOCK_SEC: u8 = 0xFF;

/// Jetons de thème (§4.3) : (surface, rule, text, text-dim, primary).
fn theme_tokens() -> (u32, u32, u32, u32, u32) {
    if unsafe { THEME_LIGHT } {
        // Thème clair : jetons `.clair` de la maquette.
        (0x00FB_F9F5, 0x00DB_D7CF, 0x0012_151F, 0x0069_696B, 0x00BF_3900)
    } else {
        // Thème sombre (défaut) : jetons `.sombre` de la maquette.
        (0x0020_222B, 0x002B_2D35, 0x00F6_F1E7, 0x008F_8E8D, 0x00FF_6B2C)
    }
}

/// Libellé de puce : titre en majuscules, ASCII, tronqué à 8 caractères.
fn chip_label(title: &[u8; 32]) -> ([u8; 8], usize) {
    let mut out = [b' '; 8];
    let mut len = 0usize;
    for &b in title.iter() {
        if b == 0 || len == 8 {
            break;
        }
        out[len] = if b >= b'a' && b <= b'z' {
            b - 32
        } else if b < 0x20 || b >= 0x7F {
            b'?'
        } else {
            b
        };
        len += 1;
    }
    while len > 0 && out[len - 1] == b' ' {
        len -= 1;
    }
    (out, len)
}

/// Dessine l'emblème 24x24 (RGB8 cuit dans le splash) en (x, y).
unsafe fn draw_emblem(x: i32, y: i32) {
    let sw = fb::width() as i32;
    let sh = fb::height() as i32;
    let fb_virt = fb::base_virt() as *mut u32;
    for dy in 0..EMBLEM_SIZE {
        for dx in 0..EMBLEM_SIZE {
            let px = x + dx as i32;
            let py = y + dy as i32;
            if px < 0 || py < 0 || px >= sw || py >= sh {
                continue;
            }
            let i = (dy * EMBLEM_SIZE + dx) * 3;
            let r = EMBLEM_RGB[i] as u32;
            let g = EMBLEM_RGB[i + 1] as u32;
            let b = EMBLEM_RGB[i + 2] as u32;
            *fb_virt.add((py as usize) * (sw as usize) + (px as usize)) =
                (r << 16) | (g << 8) | b;
        }
    }
}

/// Dessine la barre haute du bureau (§10.1) : emblème + marque à
/// gauche, une puce par fenêtre au centre (filet `primary` sur
/// l'active), bascule de thème et horloge RTC à droite. Appelé au début
/// de `paint()`, avant les fenêtres (celles-ci passent dessus).
static mut CHROME_PRINTED: bool = false;

unsafe fn desktop_chrome() {
    if !fb::is_ready() {
        return;
    }
    let sw = fb::width() as i32;
    let sh = fb::height() as i32;
    let fb_virt = fb::base_virt() as *mut u32;
    let (surface, rule, text, text_dim, primary) = theme_tokens();

    let put = |x: i32, y: i32, c: u32| unsafe {
        if x >= 0 && y >= 0 && (x as usize) < sw as usize && (y as usize) < sh as usize {
            *fb_virt.add((y as usize) * sw as usize + x as usize) = c;
        }
    };
    let fill = |x0: i32, y0: i32, w: i32, h: i32, c: u32| {
        for yy in y0..(y0 + h) {
            for xx in x0..(x0 + w) {
                put(xx, yy, c);
            }
        }
    };
    // Contour 1 px : les filets portent l'élévation, pas l'ombre (§6).
    let outline = |x0: i32, y0: i32, w: i32, h: i32, c: u32| {
        fill(x0, y0, w, 1, c);
        fill(x0, y0 + h - 1, w, 1, c);
        fill(x0, y0, 1, h, c);
        fill(x0 + w - 1, y0, 1, h, c);
    };

    // Fond de la barre + filet inférieur. Le fond de l'écran reste le
    // splash XILI dessiné au démarrage : on ne l'efface pas.
    fill(0, 0, sw, BAR_H, surface);
    fill(0, BAR_H - 1, sw, 1, rule);

    // Gauche : bouton menu (emblème + marque). L'ouverture du menu
    // viendra en P3 — la zone est pour l'instant inerte.
    draw_emblem(BAR_PAD, (BAR_H - EMBLEM_SIZE as i32) / 2);
    draw_text_fb(BAR_PAD + EMBLEM_SIZE as i32 + 8, BAR_TEXT_Y, "XILI", text);

    // Centre : une puce par fenêtre ouverte. Tri par id (ordre de
    // création) : les puces ne sautent pas quand le focus change.
    let mut entries: [(u32, [u8; 8], usize, i32); MAX_WINDOWS] =
        [(0, [b' '; 8], 0, 0); MAX_WINDOWS];
    let mut count = 0usize;
    for i in 0..WM_COUNT {
        let (id, lab, ln) = match WM_WINDOWS[i] {
            Some(ref w) => {
                let (lab, ln) = chip_label(&w.title);
                (w.id, lab, ln)
            }
            None => continue,
        };
        if ln == 0 {
            continue;
        }
        // Largeur : bordures (2) + padding (10x2) + 6 px par caractère.
        let width = ln as i32 * 6 + BAR_CHIP_PAD * 2 + 2;
        let mut j = count;
        while j > 0 && entries[j - 1].0 > id {
            entries[j] = entries[j - 1];
            j -= 1;
        }
        entries[j] = (id, lab, ln, width);
        count += 1;
    }
    // Ne pas dépasser le max-width de la maquette : on tronque les
    // dernières puces plutôt que de déborder sur les indicateurs.
    let mut total;
    loop {
        total = 0i32;
        for k in 0..count {
            total += entries[k].3 + if k > 0 { BAR_CHIP_GAP } else { 0 };
        }
        if total <= BAR_TACHES_MAX || count == 0 {
            break;
        }
        count -= 1;
    }
    let mut x = (sw - total) / 2;
    BAR_CHIP_COUNT = 0;
    for k in 0..count {
        let (id, lab, ln, w) = entries[k];
        let active = id == WM_FOCUSED as u32;
        outline(
            x,
            BAR_CHIP_Y,
            w,
            BAR_CHIP_H,
            if active { primary } else { rule },
        );
        let label = core::str::from_utf8(&lab[..ln]).unwrap_or("");
        draw_text_fb(
            x + 1 + BAR_CHIP_PAD,
            BAR_TEXT_Y,
            label,
            if active { text } else { text_dim },
        );
        BAR_CHIPS[k] = (id, x, x + w);
        BAR_CHIP_COUNT = k + 1;
        x += w + BAR_CHIP_GAP;
    }

    // Droite : bascule de thème (le libellé est le thème à basculer,
    // comme la maquette) + horloge RTC au format « DD/MM HH:MM ».
    let t = crate::rtc::now();
    let mut clock = [0u8; 11];
    clock[0] = b'0' + t.day / 10;
    clock[1] = b'0' + t.day % 10;
    clock[2] = b'/';
    clock[3] = b'0' + t.month / 10;
    clock[4] = b'0' + t.month % 10;
    clock[5] = b' ';
    clock[6] = b'0' + t.hour / 10;
    clock[7] = b'0' + t.hour % 10;
    clock[8] = b':';
    clock[9] = b'0' + t.min / 10;
    clock[10] = b'0' + t.min % 10;
    let clock_x = sw - BAR_PAD - 11 * 6;
    draw_text_fb(
        clock_x,
        BAR_TEXT_Y,
        core::str::from_utf8(&clock).unwrap_or("--/-- --:--"),
        text_dim,
    );

    let theme_label = if THEME_LIGHT { "SOMBRE" } else { "CLAIR" };
    let theme_w = theme_label.len() as i32 * 6 + 16;
    let theme_x1 = clock_x - 4;
    let theme_x0 = theme_x1 - theme_w;
    draw_text_fb(theme_x0 + 8, BAR_TEXT_Y, theme_label, text_dim);
    BAR_THEME_X0 = theme_x0;
    BAR_THEME_X1 = theme_x1;

    BAR_DRAWN = true;
    if !CHROME_PRINTED {
        CHROME_PRINTED = true;
        console::print(format_args!(
            "wm: bureau: barre haute dessinée ({}x{})\n",
            sw, sh
        ));
    }
}

/// Battement de l'horloge de la barre (appelé par le handler timer à
/// 100 Hz) : lit le RTC toutes les 100 ms et repeint le bureau quand
/// la seconde change. C'est un repeint complet — pas seulement la zone
/// de l'horloge — car une fenêtre déplacée sur la barre doit repasser
/// dessous.
pub fn tick() {
    unsafe {
        if !BAR_DRAWN || !fb::is_ready() {
            return;
        }
        CLOCK_TICK += 1;
        if CLOCK_TICK < 10 {
            return;
        }
        CLOCK_TICK = 0;
        let t = crate::rtc::now();
        if t.sec != CLOCK_SEC {
            CLOCK_SEC = t.sec;
            paint();
        }
    }
}

/// Active `id` et la monte au premier plan (z max + 1).
unsafe fn raise_window(id: i32) {
    let mut top = 0u32;
    let mut i = 0;
    while i < WM_COUNT {
        if let Some(ref w) = WM_WINDOWS[i] {
            if w.z > top {
                top = w.z;
            }
        }
        i += 1;
    }
    let mut i = 0;
    while i < WM_COUNT {
        if let Some(ref mut w) = WM_WINDOWS[i] {
            if w.id == id as u32 {
                w.z = top + 1;
                break;
            }
        }
        i += 1;
    }
    focus_window(id);
}

/// Peint toutes les fenêtres dans l'ordre z-order, puis le curseur.
pub unsafe fn paint() {
    if !fb::is_ready() {
        return;
    }

    // Bureau (barre haute) avant les fenêtres
    desktop_chrome();

    // Trier les fenêtres par z-order (premier en premier)
    sort_windows_by_z();

    // Pour chaque fenêtre, copier la surface vers le framebuffer
    // dans l'ordre z (plus le z est grand, plus haut).
    let mut i = 0;
    while i < WM_COUNT {
        let win = match WM_WINDOWS[i] {
            Some(w) => w,
            None => {
                i += 1;
                continue;
            }
        };

        // `pitch` est exprimé en octets. La destination est un pointeur
        // u32 : son stride est la largeur en pixels, pas pitch.
        if win.surface.is_null() {
            i += 1;
            continue;
        }
        let slice = unsafe { core::slice::from_raw_parts(win.surface, (win.w * win.h) as usize) };
        let screen_w = fb::width() as usize;
        let screen_h = fb::height() as usize;
        let fb_virt = fb::base_virt() as *mut u32;
        let x = win.x as usize;
        let y = win.y as usize;
        if x >= screen_w || y >= screen_h {
            i += 1;
            continue;
        }
        let rows = core::cmp::min(win.h as usize, screen_h - y);
        let cols = core::cmp::min(win.w as usize, screen_w - x);
        for row in 0..rows {
            let src = slice.as_ptr().add(row * win.w as usize);
            let dst = fb_virt.add((y + row) * screen_w + x);
            core::ptr::copy_nonoverlapping(src, dst, cols);
        }

        // ---- Barre de titre + texte (étape 2) ----
        let bar_h: i32 = 18;
        if win.w > bar_h + 4 && win.h > bar_h {
            let x0 = x as i32;
            let y0 = y as i32;
            let w = (win.w as i32).min(screen_w as i32 - x0);
            let h = bar_h.min(win.h);
            let bar_color = if win.id == WM_FOCUSED as u32 { 0x004080 } else { 0x002040 };
            for row in y0..y0 + h {
                for col in x0..x0 + w {
                    *fb_virt.add((row as usize) * screen_w + col as usize) = bar_color;
                }
            }
            let title = core::str::from_utf8(&win.title).unwrap_or("");
            let tlen = title.bytes().position(|b| b == 0).unwrap_or(title.len());
            let tstr = &title[..tlen];
            if !tstr.is_empty() {
                draw_text_fb(x0 + 4, y0 + 4, tstr, 0xFFFFFFFF);
                let mut done = false;
                unsafe {
                    if !TITLE_PRINTED[i] {
                        TITLE_PRINTED[i] = true;
                        done = true;
                    }
                }
                if done {
                    console::print(format_args!(
                        "wm: barre de titre '{}' (id {})\n",
                        tstr, win.id
                    ));
                }
            }
        }

        i += 1;
    }

    // Tracer le curseur (dernier, sur le dessus)
    if fb::cursor_ready() {
        let cx = crate::ps2::mouse_x();
        let cy = crate::ps2::mouse_y();
        if cx >= 0 && cy >= 0 && (cx as u32) < fb::width() && (cy as u32) < fb::height() {
            fb::cursor_move(cx, cy);
        }
    }

    WM_HAS_PAINTED = false;
}

// ---------------- Événements entrant ----------------

/// Mouvement de souris : `x, y` (pixels, au centre du framebuffer)
/// `buttons` : 0=none, 1=left, 2=right.
///
/// Interactions (étape 4) :
/// - clic sur une fenêtre : la focus (la plus haute au z).
/// - bouton pressé + mouvement : drag / déplacement de la fenêtre.
/// - clic sur le « X » (coin haut-droit du titre) : fermer la fenêtre.
/// - clic dans la barre haute : puce = fenêtre au premier plan,
///   bascule de thème (le menu viendra en P3).
/// - bouton relâché : finir le drag.
pub unsafe fn mouse_move(x: i32, y: i32, buttons: u8) -> bool {
    if !fb::is_ready() {
        return false;
    }
    let w = fb::width() as i32;
    let h = fb::height() as i32;
    let cx = x.clamp(0, w - 1);
    let cy = y.clamp(0, h - 1);

    if buttons != 0 {
        if DRAGGING {
            let dx = cx - DRAG_LX;
            let dy = cy - DRAG_LY;
            DRAG_LX = cx;
            DRAG_LY = cy;
            let mut i = 0;
            while i < WM_COUNT {
                if let Some(ref mut win) = WM_WINDOWS[i] {
                    if win.id == DRAG_WIN as u32 {
                        win.x = (win.x + dx).clamp(0, w - win.w);
                        win.y = (win.y + dy).clamp(0, h - win.h);
                        win.dirty = true;
                        break;
                    }
                }
                i += 1;
            }
            paint();
            evdev::push_mouse_event(dx, -dy, buttons);
            return true;
        }
        // Barre haute (§10.1) : le clic n'appartient jamais aux fenêtres.
        if cy < BAR_H {
            let mut i = 0;
            while i < BAR_CHIP_COUNT {
                let (id, x0, x1) = BAR_CHIPS[i];
                if cx >= x0 && cx < x1 {
                    raise_window(id as i32);
                    paint();
                    evdev::push_mouse_event(0, 0, buttons);
                    return true;
                }
                i += 1;
            }
            if cx >= BAR_THEME_X0 && cx < BAR_THEME_X1 {
                THEME_LIGHT = !THEME_LIGHT;
                console::print(format_args!(
                    "wm: thème → {}\n",
                    if THEME_LIGHT { "clair" } else { "sombre" }
                ));
                paint();
            }
            evdev::push_mouse_event(0, 0, buttons);
            return true;
        }
        let mut hit: Option<usize> = None;
        let mut best_z = 0u32;
        let mut i = 0;
        while i < WM_COUNT {
            if let Some(ref win) = WM_WINDOWS[i] {
                if win.x <= cx && (win.x + win.w) > cx
                    && win.y <= cy && (win.y + win.h) > cy
                {
                    if win.z > best_z {
                        best_z = win.z;
                        hit = Some(i);
                    }
                }
            }
            i += 1;
        }
        if let Some(idx) = hit {
            let (id, wx, wy, ww) = match WM_WINDOWS[idx] {
                Some(ref win) => (win.id as i32, win.x, win.y, win.w),
                None => { evdev::push_mouse_event(0, 0, buttons); return true; }
            };
            let cxx = wx + ww - 20;
            if cx >= cxx && cx < cxx + 20 && cy >= wy && cy < wy + 20 {
                destroy_window(id);
                WM_FOCUSED = -1;
                paint();
                evdev::push_mouse_event(0, 0, buttons);
                return true;
            }
            DRAGGING = true;
            DRAG_WIN = id;
            DRAG_OX = cx - wx;
            DRAG_OY = cy - wy;
            DRAG_LX = cx;
            DRAG_LY = cy;
            WM_FOCUSED = id;
            WM_HAS_PAINTED = false;
        } else {
            WM_FOCUSED = -1;
        }
        evdev::push_mouse_event(0, 0, buttons);
        true
    } else {
        if DRAGGING {
            DRAGGING = false;
            DRAG_WIN = -1;
        }
        evdev::push_mouse_event(0, 0, 0);
        true
    }
}
