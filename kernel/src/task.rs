/* ============================================================
 * task.rs — planificateur à priorités avec aging (J2.8)
 *
 * Chaque tâche possède sa propre pile noyau (32 Kio), un champ
 * `priority` (0 = plus haute) et un champ `age` (ticks d'inactivité).
 * Le scheduler (timer IRQ) :
 *   1. Sauvegarde le RSP courant (pointeur vers le bloc GPR) dans
 *      la structure de la tâche courante.
 *   2. Incrémente l'âge de toutes les tâches sauf la courante.
 *   3. Calcule la priorité effective = priority - age (saturation
 *      à 0 pour éviter l'underflow). Une tâche en attente voit sa
 *      priorité effective augmenter → fin par être sélectionnée
 *      (anti-starvation / aging).
 *   4. Sélectionne la tâche avec la priorité effective minimale ;
 *      en cas d'égalité, round-robin depuis current+1.
 *   5. Retourne le RSP de la tâche suivante → irq_common le
 *      charge, restaure les 15 GPRs, et fait iretq.
 *
 * Layout de pile d'une tâche (push décrémental, adresses croissantes) :
 *
 *   saved_rsp → [rax]                    ← GPR bloc (15 × 8 = 120 octets)
 *              [rbx]
 *              [rcx]
 *              [rdx]
 *              [rsi]
 *              [rdi]
 *              [rbp]
 *              [r8]
 *              [r9]
 *              [r10]
 *              [r11]
 *              [r12]
 *              [r13]
 *              [r14]
 *              [r15]
 *              [vector=32]              ← interrupt frame (5 × 8 = 40 octets)
 *              [error_code=0]
 *              [rip=entry]
 *              [cs=0x08]
 *              [rflags=0x202]
 *              ...                      ← repos de la pile inutilisé
 *
 * irq_common pousse les GPRs, appelle handle_irq → schedule(), qui
 * échange saved_rsp, puis irq_common pop les GPRs de la nouvelle tâche
 * et fait iretq sur son interrupt frame.
 * ============================================================ */

/// Segment sélecteur CS noyau (défini par la GDT, entrée 1).
const KERNEL_CS: u64 = 0x08;

/// Flags initial : IF=1 (interruptions activées).
const EFLAGS_IF: u64 = 0x202;

/// Vecteur timer utilisé pour l'initialisation manuelle des piles
/// de tâches (doit correspondre au timer IRQ vector dans l'IDT).
const TIMER_VECTOR: u64 = 32;

/// Nombre de registres généraux sauvegardés par irq_common (15 :
/// tous sauf RSP, qui est déduit du bloc sauvé lui-même).
pub const NGPRS: usize = 15;

/// Taille du bloc GPR sauvé (15 × 8 = 120 octets).
/// Exportée pour que handle_irq puisse retrouver l'interrupt frame
/// située juste au-dessus du bloc GPR.
pub const GPR_SAVE_SIZE: usize = NGPRS * 8;

/// Taille de l'interrupt frame [vector][error_code][rip][cs][rflags].
const FRAME_SIZE: usize = 5 * 8; // 40

/// Taille totale du bloc sauvé : GPRs + interrupt frame.
pub const TASK_FRAME_SIZE: usize = GPR_SAVE_SIZE + FRAME_SIZE; // 160

/// La pile de chaque tâche : 32 Kio, alignée à 16 octets.
pub const TASK_STACK_SIZE: usize = 32_384;

/// Nombre maximum de tâches (y compris le noyau principal).
pub const MAX_TASKS: usize = 8;

/// Priorité du noyau principal : la plus basse.
/// Le noyau est la tâche d'inactivité — il ne tourne que lorsqu'aucune
/// tâche utilisateur n'est prête (ou via l'aging).
const KERNEL_PRIORITY: u8 = 3;

/// Description d'une tâche.
#[derive(Clone, Copy)]
pub struct Task {
    /// Pile noyau de la tâche.
    #[allow(dead_code)]
    pub stack: [u8; TASK_STACK_SIZE],
    /// RSP à restaurer : pointe sur le bloc GPR sauvé.
    pub saved_rsp: u64,
    /// Priorité de la tâche (0 = plus haute).
    pub priority: u8,
    /// Nombre de ticks depuis la dernière exécution (pour l'âge).
    pub age: u64,
    /// Tâche userland : `saved_rsp` pointe sur un frame iretq, pas sur
    /// un bloc GPR. Le scheduler doit passer par `resume_ring3`.
    pub is_user: bool,
    /// Racine physique de l'espace d'adressage (0 = espace noyau).
    /// Chaque tâche userland a la sienne ; le scheduler charge CR3
    /// avec cette valeur à chaque changement de contexte.
    pub pml4: u64,
    /// Contexte sauvegardé au format IRQ (bloc GPR + [vec][err][rip]
    /// [cs][rflags][rsp][ss]) plutôt qu'au format court `resume_ring3`.
    pub irq_frame: bool,
}

/// Tableau des tâches. L'entrée 0 est toujours le noyau principal.
pub static mut TASKS: [Task; MAX_TASKS] = [
    Task {
        stack: [0; TASK_STACK_SIZE],
        saved_rsp: 0,
        priority: KERNEL_PRIORITY,
        age: 0,
        is_user: false,
        pml4: 0,
        irq_frame: false,
    };
    MAX_TASKS
];

/// Indice de la tâche courante dans TASKS.
pub static mut CURRENT: usize = 0;

/// Nombre de tâches créées (prochain ID disponible).
static mut NUM_TASKS: usize = 1; // 0 = noyau principal

/// Initialise le noyau principal.
///
/// Le noyau principal (tâche 0) est déjà en cours d'exécution sur sa
/// pile de boot. `saved_rsp` sera initialisé paresseusement par
/// `schedule()` au premier tick du timer : `schedule()` stocke toujours
/// `current_rsp` dans `TASKS[CURRENT].saved_rsp` AVANT de lire la
/// prochaine tâche, donc la valeur 0 initiale est immédiatement
/// écrasée — aucune lecture de `saved_rsp` pour la tâche 0 n'a lieu
/// avant cela.
pub unsafe fn init_main() {
    TASKS[0].saved_rsp = 0;
    TASKS[0].priority = KERNEL_PRIORITY;
    TASKS[0].age = 0;
}

/// Crée une nouvelle tâche et retourne son indice.
///
/// La pile est initialisée avec un bloc GPR (tous à 0) suivi d'un
/// interrupt frame factice ([vector=32][error_code=0][rip=entry][cs=0x08][rflags=0x202])
/// afin que iretq dans irq_common saute directement à entry après
/// le pop des GPRs.
///
/// # Sécurité
///
/// Appelé une seule fois par tâche, avant `sti`. `entry` ne doit pas
/// retourner (boucle infinie ou panic).
pub unsafe fn create_task(entry: extern "C" fn() -> !, priority: u8) -> usize {
    let id = NUM_TASKS;
    if id >= MAX_TASKS {
        return MAX_TASKS; // sentinel ENOMEM — ne pas dépasser TASKS
    }
    NUM_TASKS += 1;

    let task = &mut TASKS[id];

    // Le bloc GPR + interrupt frame (= TASK_FRAME_SIZE) est placé
    // au sommet de la pile. saved_rsp pointe sur le bloc GPR.
    let stack_top = task.stack.as_mut_ptr() as u64 + TASK_STACK_SIZE as u64;
    let rsp = stack_top - TASK_FRAME_SIZE as u64;

    // --- Zone GPR : 15 registres à 0 ---
    // (Un worker écrivant dans un registre trouvera la valeur préservée
    //  uniquement si irq_common sauvegarde/restaure correctement les GPRs.)
    let gpr_base = rsp as *mut u64;
    for i in 0..NGPRS {
        core::ptr::write_volatile(gpr_base.add(i), 0u64);
    }

    // --- Interrupt frame — immédiatement au-dessus du bloc GPR ---
    // saved_rsp + GPR_SAVE_SIZE → [vector][error_code][rip][cs][rflags]
    let frame_base = (rsp + GPR_SAVE_SIZE as u64) as *mut u64;
    core::ptr::write_volatile(frame_base.add(0), TIMER_VECTOR);   // vector
    core::ptr::write_volatile(frame_base.add(1), 0);              // error_code
    core::ptr::write_volatile(frame_base.add(2), entry as u64);   // rip
    core::ptr::write_volatile(frame_base.add(3), KERNEL_CS);      // cs
    core::ptr::write_volatile(frame_base.add(4), EFLAGS_IF);     // rflags

    task.saved_rsp = rsp;
    task.priority = priority;
    task.age = 0;
    task.is_user = false;
    task.pml4 = 0;
    task.irq_frame = false;
    id
}

/// Calcule la priorité effective d'une tâche.
///
/// effective = priority - age  (arithmétique signée i64)
///
/// Plus l'âge est grand, plus la priorité effective est basse (meilleure).
/// L'arithmétique signée évite la saturation : une tâche prioritaire 3
/// qui a attendu 5 ticks a une priorité effective de -2, battant ainsi
/// la tâche prioritaire 0 qui vient de s'exécuter (effective = 0).
#[inline]
fn effective_priority(priority: u8, age: u64) -> i64 {
    priority as i64 - age as i64
}

/// Rend la main au scheduler en élisant immédiatement la tâche `task_id`.
///
/// Utilisé au démarrage pour passer la main à la première tâche userland.
/// Construit un frame d'interruption factice et saute dessus, comme le
/// ferait `irq_common` après un tick.
pub unsafe fn yield_to(task_id: usize) {
    let rsp = TASKS[task_id].saved_rsp;

    // Charger RSP sur le frame iretq de la tâche cible, puis sauter au
    // stub de reprise — exactement le chemin de reprise d'un context
    // switch, mais sans passer par irq_common (qui retire 2 mots).
    core::arch::asm!(
        "mov rsp, {0}",
        "jmp resume_ring3",
        in(reg) rsp,
        options(noreturn)
    );
}

use core::sync::atomic::{AtomicU64, Ordering};

/// Nombre de bascules utilisateur→utilisateur déjà annoncées.
static USER_SWITCHES: AtomicU64 = AtomicU64::new(0);

/// Une tâche utilisateur est active : ne plus faire tourner les
/// workers noyau (leur frame n'est pas compatible avec un retour
/// depuis un syscall utilisateur).
pub static mut USER_RUNNING: bool = false;

/// Taille du bloc sauvegardé par `irq_common` : 15 GPRs (120 octets)
/// + [vecteur][code d'erreur][rip][cs][rflags][rsp][ss] (56 octets).
pub const USER_IRQ_BLOCK: usize = GPR_SAVE_SIZE + 7 * 8;

/// Convertit un frame court (format `resume_ring3`) en bloc IRQ,
/// afin qu'une tâche créée coopérativement puisse être préemptée.
unsafe fn ensure_irq_frame(task_id: usize) {
    let task = &mut TASKS[task_id];
    if task.irq_frame {
        return;
    }
    let short = task.saved_rsp as *const u64;
    // Lire le frame court AVANT de remettre à zéro la zone : il se
    // trouve dans les 40 derniers octets du bloc qu'on va écraser.
    let saved = [
        core::ptr::read_volatile(short),
        core::ptr::read_volatile(short.add(1)),
        core::ptr::read_volatile(short.add(2)),
        core::ptr::read_volatile(short.add(3)),
        core::ptr::read_volatile(short.add(4)),
    ];
    let top = task.stack.as_ptr() as u64 + TASK_STACK_SIZE as u64;
    let block = (top - USER_IRQ_BLOCK as u64) as *mut u64;
    core::ptr::write_bytes(block as *mut u8, 0, USER_IRQ_BLOCK);
    let frame = block.add(NGPRS);
    core::ptr::write_volatile(frame, TIMER_VECTOR as u64);   // vecteur
    core::ptr::write_volatile(frame.add(1), 0);              // erreur
    for i in 0..5 {
        core::ptr::write_volatile(frame.add(2 + i), saved[i]);
    }
    task.saved_rsp = block as u64;
    task.irq_frame = true;
}

/// Préemption timer depuis l'anneau 3.
///
/// `gpr_ptr` pointe sur le bloc GPR déposé par `irq_common`, suivi du
/// cadre complet poussé par le CPU (avec RSP/SS utilisateur). On copie
/// ce bloc dans la pile de la tâche, puis on rend la main à une autre
/// tâche utilisateur. `irq_common` charge la valeur retournée dans
/// RSP, restaure les GPRs et fait `iretq`.
pub unsafe fn schedule_user(gpr_ptr: u64) -> u64 {
    let cur = CURRENT;
    if cur >= MAX_TASKS || !TASKS[cur].is_user {
        return schedule(gpr_ptr);
    }

    let top = TASKS[cur].stack.as_ptr() as u64 + TASK_STACK_SIZE as u64;
    let block = (top - USER_IRQ_BLOCK as u64) as *mut u8;
    core::ptr::copy_nonoverlapping(gpr_ptr as *const u8, block, USER_IRQ_BLOCK);
    TASKS[cur].saved_rsp = block as u64;
    TASKS[cur].irq_frame = true;

    let mut next = MAX_TASKS;
    for i in 1..NUM_TASKS {
        if i != cur && TASKS[i].is_user {
            next = i;
            break;
        }
    }
    if next == MAX_TASKS {
        return gpr_ptr;
    }

    ensure_irq_frame(next);
    CURRENT = next;
    let root = TASKS[next].pml4;
    if root != 0 {
        crate::mm::paging::switch_to(root);
    }

    let n = USER_SWITCHES.fetch_add(1, Ordering::Relaxed);
    if n < 3 {
        crate::console::print(format_args!(
            "J3.6: preemption utilisateur {} -> {}\n", cur, next
        ));
    } else if n == 3 {
        crate::console::print(format_args!("J3.6: multitache utilisateur OK\n"));
    }
    TASKS[next].saved_rsp
}

/// Planifie la prochaine tâche — priorité avec aging (anti-starvation).
///
/// # Algorithme
///
/// 1. Incrémente l'âge de toutes les tâches sauf la courante.
///    Réinitialise l'âge de la courante à 0.
/// 2. Calcule la priorité effective = priority.saturating_sub(age)
///    pour chaque tâche. Une tâche en attente voit sa priorité
///    effective augmenter jusqu'à devenir la plus haute.
/// 3. Sélectionne la tâche avec la priorité effective minimale.
///    En cas d'égalité, round-robin (le premier trouvé après CURRENT
///    gagne) → part égale de CPU entre les tâches de même niveau.
///
/// # Arguments
///
/// `current_rsp` : RSP du bloc GPR de la tâche courante (mis en place
/// par irq_common avant l'appel).
///
/// # Retourne
///
/// Le RSP du bloc GPR de la tâche suivante. irq_common le charge,
/// pop les GPRs, et fait iretq.
pub unsafe fn schedule(current_rsp: u64) -> u64 {
    // Sauvegarde du RSP courant (pointeur vers le bloc GPR de la
    // tâche courante, posé par irq_common).
    TASKS[CURRENT].saved_rsp = current_rsp;

    let num_tasks = NUM_TASKS;
    if num_tasks <= 1 {
        return current_rsp; // rien à planifier
    }

    // 1. Met à jour l'âge : incrémente les autres, remet la courante à 0.
    for i in 0..num_tasks {
        if i != CURRENT {
            TASKS[i].age += 1;
        }
    }
    TASKS[CURRENT].age = 0;

    // 2. Trouve la tâche avec la priorité effective minimale.
    //    Round-robin : on scanne depuis CURRENT+1, le premier trouvé
    //    à égalité gagne → part égale entre tâches de même niveau.
    let mut best = CURRENT;
    let mut best_eff: i64 = effective_priority(
        TASKS[CURRENT].priority, TASKS[CURRENT].age
    );

    for i in 1..=num_tasks {
        let idx = (CURRENT + i) % num_tasks;
        // J4-C coopératif : les tâches userland ne sont jamais élues par
        // le scheduler timer (IF=0 en ring3, reprise via syscall coop).
        if TASKS[idx].is_user {
            continue;
        }
        let eff = effective_priority(TASKS[idx].priority, TASKS[idx].age);
        if eff < best_eff {
            best_eff = eff;
            best = idx;
        }
    }

    // J4-C : si la tache elue est un userland (saved_rsp pointe sur un
    // frame iretq, pas sur un bloc GPR), on passe par resume_ring3.
    // Le scheduler ne peut pas utiliser iretq directement : irq_common
    // retire les 2 premiers mots du frame (vector + error_code), ce qui
    // ne convient pas au format userland.
    let next_rsp = TASKS[best].saved_rsp;
    let is_user = TASKS[best].is_user;

    CURRENT = best;

    if is_user {
        // Charger l'espace d'adressage de la tâche avant le iretq.
        let root = TASKS[best].pml4;
        if root != 0 { crate::mm::paging::switch_to(root); }
        // Sauter au stub de reprise avec RSP sur le frame userland.
        unsafe {
            core::arch::asm!(
                "mov rsp, {0}",
                "jmp resume_ring3",
                in(reg) next_rsp,
                options(noreturn)
            );
        }
    }

    next_rsp
}
