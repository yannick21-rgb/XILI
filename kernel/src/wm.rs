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

/// Couleur du curseur logiciel (blanc semi-transparent sur un fond).
const WM_CURSOR_COLOR: u32 = 0x00FFFFFF;

/// Largeur/taille du curseur logiciel.
const WM_CURSOR_W: usize = 12;
const WM_CURSOR_H: usize = 19;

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
    // Allouer la surface (w*h pixels, RGBA 32bpp)
    let surf_bytes = ((w * h) as usize) * core::mem::size_of::<u32>();
    let surf = unsafe { slab::kmalloc(surf_bytes) };
    if surf.is_null() {
        console::print(format_args!(
            "wm: kmalloc surface {} octets échoué pour '{}'\n",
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

    console::print(format_args!(
        "wm: fenêtre '{}' id={} x={} y={} {}x{} z={}\n",
        core::str::from_utf8(title).unwrap_or("?"),
        id, x, y, w, h, WM_COUNT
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
                unsafe { slab::kfree(w.surface as *mut u8) };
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

/// Retourne vrai si `id` est la fenêtre active.
pub unsafe fn is_focused(id: i32) -> bool {
    WM_FOCUSED == id
}

/// Règle la fenêtre active (pour le clavier).
pub unsafe fn set_focus(id: i32) {
    WM_FOCUSED = id;
}

/// Class l'identifiant de la fenêtre active, ou -1 si aucune.
pub unsafe fn focused_id() -> i32 {
    WM_FOCUSED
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

/// Peint toutes les fenêtres dans l'ordre z-order, puis le curseur.
pub unsafe fn paint() {
    if !fb::is_ready() {
        return;
    }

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

        // Placer les pixels de la fenêtre dans l'image
        let pitch = fb::pitch() as usize;
        let start = ((win.y as i64) * (pitch as i64)) + (win.x as i64) * 4;

        if win.surface.is_null() {
            i += 1;
            continue;
        }
        let slice = unsafe { core::slice::from_raw_parts(win.surface, (win.w * win.h) as usize) };

        // On copie ligne par ligne pour s'adapter à pitch
        let fb_virt = (fb::base_virt() as *mut u32);
        for row in 0..win.h as usize {
            let src = slice.as_ptr().add(row * win.w as usize);
            let dst = fb_virt
                .add(((win.y + row as i32) as usize * pitch + win.x as usize));
            let len = core::cmp::min(win.w as usize, fb::width() as usize - win.x as usize);
            if dst <= fb_virt.add((fb::width() as usize - 1) * pitch) {
                core::ptr::copy_nonoverlapping(src, dst, len);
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

/// Alias pour compatibilité : `paint()` appelle `paint_now()`.
pub unsafe fn paint_now() {
    if !WM_HAS_PAINTED {
        paint();
    }
}

/// Alias retournant le nombre de fenêtres dessinées.
pub unsafe fn paint_y() -> usize {
    let n = WM_COUNT;
    paint_now();
    n
}

// ---------------- Événements entrant ----------------

/// Mouvement de souris : `x, y` (pixels, au centre du framebuffer)
/// `buttons` : 0=no button, 1=left, 2=right.
/// Retourne vrai si un événement a été déclenché (cliquer, etc.).
pub unsafe fn mouse_move(x: i32, y: i32, buttons: u8) -> bool {
    if !fb::is_ready() {
        return false;
    }
    // S'assurer que le curseur reste dans les limites
    let w = fb::width() as i32;
    let h = fb::height() as i32;
    let cx = x.clamp(0, w - 1);
    let cy = y.clamp(0, h - 1);

    // Si un bouton est pressé, il peut sélectionner/activer une fenêtre
    if buttons != 0 {
        // Trouver la fenêtre sous le curseur
        let mut hit = -1i32;
        let mut i = 0;
        while i < WM_COUNT {
            if let Some(ref win) = WM_WINDOWS[i] {
                if win.x <= cx
                    && (win.x + win.w) > cx
                    && win.y <= cy
                    && (win.y + win.h) > cy
                {
                    hit = win.id as i32;
                    break;
                }
            }
            i += 1;
        }
        if hit >= 0 {
            WM_FOCUSED = hit;
            WM_HAS_PAINTED = false;
            // Notification via evdev (pour l'application)
            evdev::push_mouse_event(0, 0, 0);
        } else {
            // Pas de fenêtre sous le curseur : désactiver la focus
            if WM_FOCUSED >= 0 {
                WM_FOCUSED = -1;
                evdev::push_mouse_event(0, 0, 0);
            }
        }
    } else {
        // Pas de bouton pressé : uniquement déplacer le curseur
        evdev::push_mouse_event(0, 0, 0);
    }

    true
}

/// Événement clavier (scancode, pressé/relâché). Routé vers la fenêtre
/// active.
pub unsafe fn key_event(scancode: u8, pressed: bool) -> bool {
    if WM_FOCUSED < 0 {
        return false;
    }
    // Envoyer un événement clavier via evdev (routeur vers l'application)
    evdev::push_key_event(scancode, pressed, false);
    true
}

// ---------------- Aide ----------------

/// Prévisualisation texte d'une fenêtre.
pub unsafe fn window_desc(win: &Window) -> i32 {
    win.id as i32
}
