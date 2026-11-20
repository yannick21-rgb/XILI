//! J7 — Graphique et compositor : framebuffer + curseur + evdev.
//!
//! J7-B1 : Contrôleur PS/2 (clavier/souris) — `ps2.rs`.
//! J7-B2 : Curseur graphique logiciel — `fb.rs` (cursor_init/move/ready).
//! J7-B3 : evdev — enregistrement des événements clavier/mouse.

use self::evdev::KeyCode;

/// Événement evdev brut (prototype, J7-B3).
#[derive(Clone, Copy, Debug)]
pub enum EvdevEvent {
    Key {
        /// Code de clé (traduit PS/2 → clé).
        code: KeyCode,
        pressed: bool,
        repeated: bool,
    },
    Mouse { dx: i32, dy: i32, buttons: u8 },
    Touchpad { x: u32, y: u32 },
}

pub mod evdev;

/// Lecteur d'événements evdev (file d'attente circulaire).
#[derive(Clone)]
pub struct EvdevReader {
    buffer: [EvdevEvent; 32],
    head: usize,
    tail: usize,
    count: usize,
}

impl EvdevReader {
    pub fn new() -> Self {
        EvdevReader {
            buffer: [EvdevEvent::Key {
                code: evdev::KeyCode::Unknown,
                pressed: false,
                repeated: false,
            }; 32],
            head: 0,
            tail: 0,
            count: 0,
        }
    }

    pub fn push(&mut self, evt: EvdevEvent) {
        if self.count < self.buffer.len() {
            self.buffer[self.head] = evt;
            self.head = (self.head + 1) % self.buffer.len();
            self.count += 1;
        }
    }

    pub fn pop(&mut self) -> Option<EvdevEvent> {
        if self.count == 0 {
            return None;
        }
        let evt = self.buffer[self.tail];
        self.tail = (self.tail + 1) % self.buffer.len();
        self.count -= 1;
        Some(evt)
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn len(&self) -> usize {
        self.count
    }
}

/// Périphérique evdev (prototype).
pub struct EvdevDevice {
    reader: EvdevReader,
    name: [u8; 32],
}

impl EvdevDevice {
    pub fn new() -> Self {
        let mut name = [0; 32];
        name[..b"evdev-mouse".len()].copy_from_slice(b"evdev-mouse");
        EvdevDevice {
            reader: EvdevReader::new(),
            name,
        }
    }

    pub fn reader(&mut self) -> &mut EvdevReader {
        &mut self.reader
    }

    pub fn name(&self) -> &[u8] {
        &self.name
    }
}
