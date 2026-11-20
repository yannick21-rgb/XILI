//! J7-B3 — evdev (clavier/souris/touchpad).
//!
//! Enregistre les périphériques evdev, convertit les bytes PS/2 en événements
//! clavier/mouse/touchpad, et fournit l'interface de lecture :
//! `evdev_register` / `evdev_read`.
//!
//! Usage :
//!   unsafe {
//!       input::evdev::evdev_register("mouse", input::evdev::DeviceType::Mouse)?;
//!       input::evdev::evdev_register("keyboard", input::evdev::DeviceType::Keyboard)?;
//!   }
//!   let mut buf = [input::evdev::EvdevEvent::Key { .. }; 32];
//!   let n = input::evdev::evdev_read("mouse", &mut buf);
//!
//! Le curseur (J7-B2) est géré séparément dans `fb.rs` : `ps2::mouse_byte`
//! appelle déjà `fb::cursor_move`, et l'evdev ajoute les mêmes effets
//! dans le buffer de lecture pour les applications.

use crate::input::{EvdevEvent, EvdevReader};

/// Type de périphérique evdev.
#[derive(Clone, Copy, Debug)]
pub enum DeviceType {
    Keyboard,
    Mouse,
    Touchpad,
}

impl DeviceType {
    pub const fn as_str(self) -> &'static str {
        match self {
            DeviceType::Keyboard => "keyboard",
            DeviceType::Mouse => "mouse",
            DeviceType::Touchpad => "touchpad",
        }
    }
}

/// Information complète d'un périphérique evdev.
pub struct DeviceInfo {
    pub name: [u8; 32],
    pub device_type: DeviceType,
    pub reader: EvdevReader,
}

/// Tableau de registres des périphériques evdev.
const MAX_DEVICES: usize = 8;

static mut DEVICES: [Option<DeviceInfo>; MAX_DEVICES] = [const { None }; MAX_DEVICES];
static mut DEVICES_COUNT: usize = 0;

/// Enregistre un périphérique evdev.
pub fn evdev_register(info: DeviceInfo) -> Result<(), &'static str> {
    unsafe {
        if DEVICES_COUNT < MAX_DEVICES {
            DEVICES[DEVICES_COUNT] = Some(info);
            DEVICES_COUNT += 1;
            Ok(())
        } else {
            Err("evdev: tableau de périphériques complet")
        }
    }
}

/// Lit les événements disponibles pour un périphérique.
pub fn evdev_read(name: &[u8], buf: &mut [EvdevEvent]) -> usize {
    unsafe {
        for i in 0..DEVICES_COUNT {
            if let Some(ref mut dev) = DEVICES[i] {
                let dev_name_len = dev.name.iter().position(|&b| b == 0).unwrap_or(dev.name.len());
                if &dev.name[..dev_name_len] == name {
                    let count = dev.reader.len().min(buf.len());
                    for j in 0..count {
                        buf[j] = dev.reader.pop().unwrap();
                    }
                    return count;
                }
            }
        }
    }
    0
}

/// Nombre total d'événements dans tous les périphériques.
pub fn evdev_pending() -> usize {
    unsafe {
        let mut total = 0;
        for i in 0..DEVICES_COUNT {
            if let Some(ref dev) = DEVICES[i] {
                total += dev.reader.len();
            }
        }
        total
    }
}

/// Pousse un événement clavier traduit (PS/2 → clé).
pub fn push_key_event(scancode: u8, pressed: bool, repeated: bool) {
    let key = translate_scancode(scancode);
    let evt = EvdevEvent::Key {
        code: key,
        pressed,
        repeated,
    };
    unsafe {
        for i in 0..DEVICES_COUNT {
            if let Some(ref mut dev) = DEVICES[i] {
                if matches!(dev.device_type, DeviceType::Keyboard) {
                    dev.reader.push(evt);
                }
            }
        }
    }
}

/// Pousse un événement souris dans le lecteur souris (IRQ-safe).
pub fn push_mouse_event(dx: i32, dy: i32, buttons: u8) {
    unsafe {
        for i in 0..DEVICES_COUNT {
            if let Some(ref mut dev) = DEVICES[i] {
                if matches!(dev.device_type, DeviceType::Mouse) {
                    dev.reader.push(EvdevEvent::Mouse { dx, dy, buttons });
                }
            }
        }
    }
}

/// Code de clé générique (userland).
#[derive(Clone, Copy, Debug)]
pub enum KeyCode {
    Unknown,
    Escape,
    Key1,
    Key2,
    Key3,
    Key4,
    Key5,
    Key6,
    Key7,
    Key8,
    Key9,
    Key0,
    Minus,
    Equal,
    Backspace,
    Tab,
    Q,
    W,
    E,
    R,
    T,
    Y,
    U,
    I,
    O,
    P,
    BracketLeft,
    BracketRight,
    Enter,
    LeftControl,
    KeyA,
    KeyS,
    KeyD,
    KeyF,
    KeyG,
    KeyH,
    KeyJ,
    KeyK,
    KeyL,
    Semicolon,
    Quote,
    Grave,
    LeftShift,
    Backslash,
    KeyZ,
    KeyX,
    KeyC,
    KeyV,
    KeyB,
    KeyN,
    KeyM,
    Comma,
    Period,
    Slash,
    RightShift,
    Multiply,
    LeftAlt,
    Space,
    CapsLock,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    NumLock,
    ScrollLock,
    Kp7,
    Kp8,
    Kp9,
    KpMinus,
    Kp4,
    Kp5,
    Kp6,
    KpPlus,
    Kp1,
    Kp2,
    Kp3,
    Kp0,
    KpPeriod,
    F11,
    F12,
}

impl KeyCode {
    /// Code `KEY_*` de l'ABI Linux evdev.
    pub const fn linux_code(self) -> u16 {
        match self {
            Self::Escape => 1, Self::Key1 => 2, Self::Key2 => 3, Self::Key3 => 4,
            Self::Key4 => 5, Self::Key5 => 6, Self::Key6 => 7, Self::Key7 => 8,
            Self::Key8 => 9, Self::Key9 => 10, Self::Key0 => 11, Self::Minus => 12,
            Self::Equal => 13, Self::Backspace => 14, Self::Tab => 15, Self::Q => 16,
            Self::W => 17, Self::E => 18, Self::R => 19, Self::T => 20, Self::Y => 21,
            Self::U => 22, Self::I => 23, Self::O => 24, Self::P => 25,
            Self::BracketLeft => 26, Self::BracketRight => 27, Self::Enter => 28,
            Self::LeftControl => 29, Self::KeyA => 30, Self::KeyS => 31,
            Self::KeyD => 32, Self::KeyF => 33, Self::KeyG => 34, Self::KeyH => 35,
            Self::KeyJ => 36, Self::KeyK => 37, Self::KeyL => 38, Self::Semicolon => 39,
            Self::Quote => 40, Self::Grave => 41, Self::LeftShift => 42,
            Self::Backslash => 43, Self::KeyZ => 44, Self::KeyX => 45, Self::KeyC => 46,
            Self::KeyV => 47, Self::KeyB => 48, Self::KeyN => 49, Self::KeyM => 50,
            Self::Comma => 51, Self::Period => 52, Self::Slash => 53,
            Self::RightShift => 54, Self::Multiply => 55, Self::LeftAlt => 56,
            Self::Space => 57, Self::CapsLock => 58, Self::F1 => 59, Self::F2 => 60,
            Self::F3 => 61, Self::F4 => 62, Self::F5 => 63, Self::F6 => 64,
            Self::F7 => 65, Self::F8 => 66, Self::F9 => 67, Self::F10 => 68,
            Self::NumLock => 69, Self::ScrollLock => 70, Self::Kp7 => 71, Self::Kp8 => 72,
            Self::Kp9 => 73, Self::KpMinus => 74, Self::Kp4 => 75, Self::Kp5 => 76,
            Self::Kp6 => 77, Self::KpPlus => 78, Self::Kp1 => 79, Self::Kp2 => 80,
            Self::Kp3 => 81, Self::Kp0 => 82, Self::KpPeriod => 83,
            Self::F11 => 87, Self::F12 => 88, Self::Unknown => 0,
        }
    }
}

// Table de correspondance PS/2 scancode set 1 -> KeyCode
fn translate_scancode(scancode: u8) -> KeyCode {
    match scancode {
        0x01 => KeyCode::Escape,
        0x02 => KeyCode::Key1,
        0x03 => KeyCode::Key2,
        0x04 => KeyCode::Key3,
        0x05 => KeyCode::Key4,
        0x06 => KeyCode::Key5,
        0x07 => KeyCode::Key6,
        0x08 => KeyCode::Key7,
        0x09 => KeyCode::Key8,
        0x0A => KeyCode::Key9,
        0x0B => KeyCode::Key0,
        0x0C => KeyCode::Minus,
        0x0D => KeyCode::Equal,
        0x0E => KeyCode::Backspace,
        0x0F => KeyCode::Tab,
        0x10 => KeyCode::Q,
        0x11 => KeyCode::W,
        0x12 => KeyCode::E,
        0x13 => KeyCode::R,
        0x14 => KeyCode::T,
        0x15 => KeyCode::Y,
        0x16 => KeyCode::U,
        0x17 => KeyCode::I,
        0x18 => KeyCode::O,
        0x19 => KeyCode::P,
        0x1A => KeyCode::BracketLeft,
        0x1B => KeyCode::BracketRight,
        0x1C => KeyCode::Enter,
        0x1D => KeyCode::LeftControl,
        0x1E => KeyCode::KeyA,
        0x1F => KeyCode::KeyS,
        0x20 => KeyCode::KeyD,
        0x21 => KeyCode::KeyF,
        0x22 => KeyCode::KeyG,
        0x23 => KeyCode::KeyH,
        0x24 => KeyCode::KeyJ,
        0x25 => KeyCode::KeyK,
        0x26 => KeyCode::KeyL,
        0x27 => KeyCode::Semicolon,
        0x28 => KeyCode::Quote,
        0x29 => KeyCode::Grave,
        0x2A => KeyCode::LeftShift,
        0x2B => KeyCode::Backslash,
        0x2C => KeyCode::KeyZ,
        0x2D => KeyCode::KeyX,
        0x2E => KeyCode::KeyC,
        0x2F => KeyCode::KeyV,
        0x30 => KeyCode::KeyB,
        0x31 => KeyCode::KeyN,
        0x32 => KeyCode::KeyM,
        0x33 => KeyCode::Comma,
        0x34 => KeyCode::Period,
        0x35 => KeyCode::Slash,
        0x36 => KeyCode::RightShift,
        0x37 => KeyCode::Multiply,
        0x38 => KeyCode::LeftAlt,
        0x39 => KeyCode::Space,
        0x3A => KeyCode::CapsLock,
        0x3B => KeyCode::F1,
        0x3C => KeyCode::F2,
        0x3D => KeyCode::F3,
        0x3E => KeyCode::F4,
        0x3F => KeyCode::F5,
        0x40 => KeyCode::F6,
        0x41 => KeyCode::F7,
        0x42 => KeyCode::F8,
        0x43 => KeyCode::F9,
        0x44 => KeyCode::F10,
        0x45 => KeyCode::NumLock,
        0x46 => KeyCode::ScrollLock,
        0x47 => KeyCode::Kp7,
        0x48 => KeyCode::Kp8,
        0x49 => KeyCode::Kp9,
        0x4A => KeyCode::KpMinus,
        0x4B => KeyCode::Kp4,
        0x4C => KeyCode::Kp5,
        0x4D => KeyCode::Kp6,
        0x4E => KeyCode::KpPlus,
        0x4F => KeyCode::Kp1,
        0x50 => KeyCode::Kp2,
        0x51 => KeyCode::Kp3,
        0x52 => KeyCode::Kp0,
        0x53 => KeyCode::KpPeriod,
        0x57 => KeyCode::F11,
        0x58 => KeyCode::F12,
        _ => KeyCode::Unknown,
    }
}
