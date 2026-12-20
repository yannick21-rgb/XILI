/* ============================================================
 * irq.rs — gestion des interruptions matérielles (IRQ)
 *
 * J2.6 : après le remappage du PIC (pic.rs), les IRQ 0..15
 * arrivent sur les vecteurs 32..47. Ce module :
 *
 *   - programme le PIT pour un tick de 100 Hz (IRQ 0 → 32)
 *   - fournit `handle_irq`, point d'entrée commun des stubs ASM
 *   - gestionnaire timer : incrémente un tick counter
 *   - gestionnaire clavier : lit le scancode sur le port 0x60
 *
 * Le handler envoie un EOI au PIC avant de retourner ; le stub
 * ASM fait ensuite `iretq` pour reprendre l'exécution interrompue.
 * ============================================================ */

use crate::io::{inb, outb};
use crate::pic;

use crate::idt::ExceptionFrame;

/* ------------------------------------------------------------
 * PIT (Programmable Interval Timer 8254)
 * ------------------------------------------------------------ */

const PIT_CHANNEL0: u16 = 0x40;
const PIT_COMMAND: u16 = 0x43;

const PIT_FREQUENCY: u32 = 1_193_180; // Hz d'origine du PIT
const TIMER_HZ: u32 = 100;             // tick cible

/* ------------------------------------------------------------
 * Compteurs — volatile statics, protégés par les interrupt gates
 * (IF=0 pendant le handler → pas de concurrence réelle).
 * ------------------------------------------------------------ */

/// Nombre de ticks depuis le démarrage du timer.
static mut TICK_COUNT: u64 = 0;

/// Dernier scancode clavier reçu.
#[allow(dead_code)]
static mut LAST_SCANCODE: u8 = 0;

/// Nombre total de scancodes reçus.
#[allow(dead_code)]
static mut KEY_COUNT: u64 = 0;

/// Incrémente le tick counter. Appelé depuis l'handler timer.
#[inline]
fn tick() {
    unsafe {
        let v = core::ptr::read_volatile(core::ptr::addr_of!(TICK_COUNT));
        core::ptr::write_volatile(core::ptr::addr_of_mut!(TICK_COUNT), v + 1);
    }
}

/* ------------------------------------------------------------
 * PIT programming
 * ------------------------------------------------------------ */

/// Programme le PIT pour des interruptions à `TIMER_HZ` Hz.
///
/// # Sécurité
///
/// Appelé une seule fois, avant `sti`. Mode 2 (rate generator),
/// accès lobyte/hibyte, canal 0, binaire.
unsafe fn init_timer() {
    let divisor = (PIT_FREQUENCY / TIMER_HZ) as u16;

    outb(PIT_COMMAND, 0x36); // commande : canal 0, lobyte+hibyte, mode 2, binaire
    outb(PIT_CHANNEL0, (divisor & 0xFF) as u8); // diviseur bas
    outb(PIT_CHANNEL0, (divisor >> 8) as u8);  // diviseur haut
}

/* ------------------------------------------------------------
 * Handlers IRQ
 * ------------------------------------------------------------ */

/// Handler timer (IRQ 0, vecteur 32).
///
/// Incrémente le tick counter. Le PIT tourne à ~100 Hz.
fn handle_timer() {
    crate::serial::write_byte(b'T');
    tick();
    // Horloge de la barre haute : une lecture CMOS toutes les 100 ms,
    // repeint du bureau quand la seconde change (wm::tick est no-op
    // tant que la barre n'a pas été dessinée une première fois).
    crate::wm::tick();
}

const KEYBOARD_BUFFER_SIZE: usize = 64;

/// Buffer circulaire de scancodes clavier.
static mut KEYBOARD_BUFFER: [u8; KEYBOARD_BUFFER_SIZE] = [0; KEYBOARD_BUFFER_SIZE];
static mut KEYBOARD_BUFFER_END: usize = 0;
static mut KEYBOARD_BUFFER_COUNT: usize = 0;

/// Ajoute un scancode dans le buffer circulaire.
fn keyboard_buffer_push(sc: u8) {
    unsafe {
        if KEYBOARD_BUFFER_COUNT < KEYBOARD_BUFFER_SIZE {
            KEYBOARD_BUFFER[KEYBOARD_BUFFER_END] = sc;
            KEYBOARD_BUFFER_END = (KEYBOARD_BUFFER_END + 1) % KEYBOARD_BUFFER_SIZE;
            KEYBOARD_BUFFER_COUNT += 1;
        }
    }
}

/// Handler clavier (IRQ 1, vecteur 33).
///
/// Lit le scancode sur le port 0x60 et le stocke dans le buffer
/// circulaire pour lecture par l'espace utilisateur.
fn handle_keyboard() {
    // Même garde que handle_mouse : ne jamais lire le tampon de sortie si
    // le 8042 n'y a pas de donnée (IRQ parasite → octet périmé).
    let st = inb(0x64);
    if st & 0x01 == 0 || st & 0x20 != 0 {
        return;
    }
    let sc = inb(0x60);
    keyboard_buffer_push(sc);
    unsafe {
        let k = core::ptr::read_volatile(core::ptr::addr_of!(KEY_COUNT));
        core::ptr::write_volatile(core::ptr::addr_of_mut!(KEY_COUNT), k + 1);
    }
    // Set 1 envoie le bit haut à 1 pour une relâchement (break code).
    crate::input::evdev::push_key_event(sc, sc & 0x80 == 0, false);
}

/// Handler souris (IRQ 12, vecteur 44).
fn handle_mouse() {
    // IRQ12 peut être une requête « parasite » : le 8259 arme sa demande
    // (bit IRR) quand l'ACK 0xFA de la souris est mis en file — IRQ12 est
    // encore masqué à ce moment (voir `ps2::init`). Le `unmask` qui suit
    // livre alors cette demande alors que le tampon de sortie du 8042 est
    // VIDE : lire 0x60 renverrait alors la dernière valeur lue (périmée =
    // 0xFA), un octet parasite qui décale le regroupement des paquets
    // souris en 3 et fausse dx/dy.
    //
    // Correctif : on teste le registre de statut 0x64 avant de lire.
    //   bit 0 (0x01) = OBF  : une donnée est présente dans le tampon
    //   bit 5 (0x20) = AUX  : la donnée provient de la souris
    // Si OBF est vide : requête parasite, rien à lire (l'EOI part dans
    // handle_irq). Si AUX est absent : l'octet appartient au clavier.
    let st = inb(0x64);
    if st & 0x01 == 0 || st & 0x20 == 0 {
        return;
    }
    let b = inb(0x60);
    unsafe { crate::ps2::mouse_byte(b); }
}

/// Point d'entrée commun — appelé par `irq_common` en ASM.
///
/// J2.8 : `gpr_ptr` pointe vers le bloc GPR sauvé par irq_common
/// (15 registres, 120 octets). L'interrupt frame [vector][error_code]
/// [rip][cs][rflags] se trouve juste au-dessus, à gpr_ptr + GPR_SAVE_SIZE.
///
/// # Comportement
///
/// Dépile le vecteur, appelle le handler approprié, envoie un EOI
/// au PIC, puis retourne. Le stub ASM fait `iretq` pour reprendre
/// l'exécution interrompue. Sur le timer (vecteur 32), appelle
/// schedule() qui retourne le RSP de la tâche suivante.
///
/// # Argument
///
/// `gpr_ptr` : RSP après le push des GPRs par irq_common. Pointe
/// vers le bloc GPR au sommet de la pile.
///
/// # Retourne
///
/// Le GPR pointer (RSP) de la tâche suivante — soit `gpr_ptr` lui-même
/// (même tâche, IRQ non-timer), soit le résultat de schedule() (timer).
#[no_mangle]
pub extern "C" fn handle_irq(gpr_ptr: u64) -> u64 {
    // L'interrupt frame est au-dessus du bloc GPR.
    let frame_ptr =
        (gpr_ptr + crate::task::GPR_SAVE_SIZE as u64) as *const ExceptionFrame;
    let f = unsafe { &*frame_ptr };

    match f.vector {
        32 => handle_timer(),
        33 => handle_keyboard(),
        44 => handle_mouse(),
        // IRQ 3 (vecteur 35) : virtio-net. Le numéro exact dépend du
        // slot PCI ; on délègue au driver qui vérifie s'il est prêt.
        _ => {
            unsafe { crate::net::virtio_net::handle_irq() };
        }
    }

    // EOI : le IRQ est vector - 32 (remappage PIC).
    pic::eoi((f.vector - 32) as u8);

    // J2.7 : sur le timer (vecteur 32), on planifie la prochaine tâche.
    // handle_irq retourne le GPR ptr de la tâche suivante — irq_common
    // le charge, pop les GPRs, et iretq, restaurant le contexte suivant.
    // Pour les autres IRQ, on renvoie gpr_ptr (pas de switch).
    //
    // J3.6 : préemption des tâches utilisateur. Le CPU a poussé
    // RSP/SS utilisateur au-dessus du cadre IRQ : on peut sauvegarder
    // le contexte complet et reprendre une autre tâche ring 3.
    // Tant qu'un utilisateur est actif, les workers noyau sont figés :
    // leur contexte ne peut pas être repris depuis un syscall ring 3.
    if f.vector == 32 {
        if (f.cs & 3) == 3 {
            return unsafe { crate::task::schedule_user(gpr_ptr) };
        }
        if !unsafe { crate::task::USER_RUNNING } {
            return unsafe { crate::task::schedule(gpr_ptr) };
        }
    }

    gpr_ptr
}

/* ------------------------------------------------------------
 * Compteurs publics — pour le test et le diagnostic.
 * ------------------------------------------------------------ */

/// Nombre de ticks de timer depuis le démarrage.
pub fn ticks() -> u64 {
    unsafe { core::ptr::read_volatile(core::ptr::addr_of!(TICK_COUNT)) }
}

/// Dernier scancode clavier reçu.
#[allow(dead_code)]
pub fn last_scancode() -> u8 {
    unsafe { core::ptr::read_volatile(core::ptr::addr_of!(LAST_SCANCODE)) }
}

/// Nombre total de scancodes reçus.
#[allow(dead_code)]
pub fn key_count() -> u64 {
    unsafe { core::ptr::read_volatile(core::ptr::addr_of!(KEY_COUNT)) }
}

/* ------------------------------------------------------------
 * Initialisation.
 *
 * Remappe le PIC, programme le PIT, puis active IRQ 0 (timer)
 * et IRQ 1 (clavier). Appelée APRÈS idt::init() (qui charge l'IDT).
 * ============================================================= */

pub unsafe fn init() {
    pic::init();
    init_timer();
}
