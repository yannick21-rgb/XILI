//! rtc.rs — horloge temps réel (CMOS/RTC, ports 0x70/0x71).
//!
//! Lecture seule : heure, minute, seconde, jour, mois. Le RTC est en BCD
//! par défaut (status B, bit DM = 0) et peut être en mode 12 h (bit 24H =
//! 0, bit 7 de l'heure = PM). L'attente de fin de mise à jour (UIP,
//! status A bit 7) est bornée et courte : ce code est appelé depuis le
//! handler timer (IRQ 0), il ne doit jamais bloquer l'interruption.

use crate::io::{inb, outb};

const CMOS_IDX: u16 = 0x70;
const CMOS_DATA: u16 = 0x71;

/// Garde anti-blocage pour l'attente UIP : ~50 000 lectures de port.
/// Une mise à jour RTC dure ~224 µs, largement couvertes ici ; si le CMOS
/// est absent ou bloque, on rend l'heure lue sans boucler indéfiniment.
const UIP_GUARD: u32 = 50_000;

#[derive(Clone, Copy)]
pub struct Time {
    pub hour: u8,
    pub min: u8,
    pub sec: u8,
    pub day: u8,
    pub month: u8,
}

/// Lit un registre CMOS.
fn cmos(reg: u8) -> u8 {
    outb(CMOS_IDX, reg);
    inb(CMOS_DATA)
}

/// Convertit une valeur BCD en binaire.
fn bcd(v: u8) -> u8 {
    (v & 0x0F) + (v >> 4) * 10
}

/// Heure courante du RTC.
pub fn now() -> Time {
    // UIP (update-in-progress) : le RTC verrouille ses registres ~224 µs
    // pendant la mise à jour. On attend la fin, avec une garde bornée.
    let mut guard = 0u32;
    while cmos(0x0A) & 0x80 != 0 && guard < UIP_GUARD {
        guard += 1;
    }

    let status_b = cmos(0x0B);
    let bcd_mode = status_b & 0x04 == 0; // DM : 0 = BCD, 1 = binaire
    let mode_24h = status_b & 0x02 != 0; // 24H : 1 = 24 heures

    let conv = |v: u8| if bcd_mode { bcd(v) } else { v };

    let hour_raw = cmos(0x04);
    let hour = if mode_24h {
        conv(hour_raw)
    } else {
        // Mode 12 h : bit7 = PM, les 6 bas bits en BCD (1..12).
        let pm = hour_raw & 0x80 != 0;
        let h12 = conv(hour_raw & 0x7F);
        (h12 % 12) + if pm { 12 } else { 0 }
    };

    Time {
        hour,
        min: conv(cmos(0x02)),
        sec: conv(cmos(0x00)),
        day: conv(cmos(0x07)),
        month: conv(cmos(0x08)),
    }
}
