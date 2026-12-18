/* ============================================================
 * syscall.rs — appels système x86-64 (J3.2)
 *
 * `syscall`/`sysret` utilisent les MSRs suivants :
 *
  *   IA32_STAR   (0xC000_0081) : sélecteurs CS/SS noyau et utilisateur
  *   IA32_LSTART  (0xC000_0082) : adresse de l'entrée syscall
  *   IA32_FMASK   (0xC000_0084) : masque de bits RFLAGS à effacer (IF|TF)
  *   IA32_EFER    (0xC000_0080) : bit SCE (System Call Extensions)
  *
  * NOTE: QEMU 8.x TCG utilise des indices MSR internes (0xC000_0081-0xC000_0084)
 /// au lieu des valeurs standard x86 (0xC000_0008-0xC000_000A). Le helper_wrmsr
 /// de QEMU compare ECX contre 0xC0000081/0x82/0x84 — les valeurs standard
 /// (0xC0000008/0x09/0x0A) sont silencieusement ignorées (pas de case match).
 *
 * Convention d'appel (Linux x86-64) :
 *
 *   rax = numéro de syscall
 *   rdi, rsi, rdx, r10, r8, r9 = arguments
 *   rax = valeur de retour (ou -errno)
 *
 * Le CPU sauvegarde RIP dans RCX et RFLAGS dans R11 avant d'entrer
 * dans le handler. `sysret` utilise RCX comme RIP de retour et R11
 * comme RFLAGS de retour.
 *
 * Le handler `syscall_entry` (isr.s) :
 *   1. Sauvegarde les 15 GPRs sur la pile noyau (même layout que irq_common)
 *   2. Appelle handle_syscall(gpr_ptr) — lit/modifie le bloc
 *   3. Restore les GPRs (RCX, R11)
 *   4. Si SYSCALL_TEST_DONE=0 : `sysret` → retour en anneau 3
 *      Si SYSCALL_TEST_DONE=1 : `iretq` → retour en anneau 0 (J3.2 test done)
 * ============================================================ */

use core::arch::asm;

use crate::task;

/* ------------------------------------------------------------
 * MSRs
 * ------------------------------------------------------------ */

/// IA32_EFER — Extended Feature Enable Register.
const MSR_EFER: u32 = 0xC000_0080;
/// IA32_STAR — kernel/user CS/SS selectors.
/// QEMU 8.x TCG internal MSR index (NOT standard 0xC0000008).
const MSR_STAR: u32 = 0xC000_0081;
/// IA32_LSTAR — syscall entry point.
/// QEMU 8.x TCG internal MSR index (NOT standard 0xC0000009).
const MSR_LSTAR: u32 = 0xC000_0082;
/// IA32_FMASK — RFLAGS bits cleared by syscall.
/// QEMU 8.x TCG internal MSR index (NOT standard 0xC000000A).
const MSR_FMASK: u32 = 0xC000_0084;

/// Bit SCE dans EFER (System Call Extensions).
const EFR_SCE: u64 = 1 << 0;

/* ------------------------------------------------------------
 * Sélecteurs pour MSR_STAR
 * ------------------------------------------------------------ */

/// Base des sélecteurs SYSRET — STAR[63:48]. SYSRET ajoute 16 au CS et 8
/// au SS, donc USER_CS=0x30 exige une base 0x20.
const STAR_SYSRET_BASE: u64 = crate::tss::USER_CS as u64 - 0x10;
/// Code segment 64-bit (L=1) pour syscall — STAR[47:32].
/// Utilise KERNEL_CS64 (0x38) et non KERNEL_CS (0x08) : le noyau ne peut
/// pas faire de far-jump pour recharger CS, donc 0x08 garde L=0 (hérité du
/// bootloader). Mais `syscall` entre en R0 via ce sélecteur → il faut L=1
/// pour que le handler exécute en 64-bit mode.
const STAR_KERNEL_CS: u64 = crate::tss::KERNEL_CS64 as u64;
/// USER_CS source value for the low STAR field (QEMU compatibility).
const STAR_USER_CS: u64 = crate::tss::USER_CS as u64;
/// USER_DS source value for the low STAR field (QEMU compatibility).
const STAR_USER_SS: u64 = crate::tss::USER_DS as u64;

/// RFLAGS masqués par `syscall` : IF (bit 9) + TF (bit 8).
const FMASK: u64 = 0x202;

/* ------------------------------------------------------------
 * Numéros de syscall (Linux x86-64)
 * ------------------------------------------------------------ */

const SYS_READ: u64 = 0;
const SYS_WRITE: u64 = 1;
const SYS_OPEN: u64 = 2;
const SYS_CLOSE: u64 = 3;
const SYS_EXIT: u64 = 60;
const SYS_EXIT_GROUP: u64 = 231;
const SYS_GETPID: u64 = 39;
const SYS_SENDFILE: u64 = 40;
const SYS_WRITEV: u64 = 20;
const SYS_TIME: u64 = 201;
const SYS_GETUID: u64 = 102;
const SYS_GETPPID: u64 = 110;
const SYS_GETGID: u64 = 104;
const SYS_GETEUID: u64 = 106;
const SYS_GETEGID: u64 = 105;
const SYS_READLINKAT: u64 = 267;
const SYS_PRLIMIT64: u64 = 302;
const SYS_RSEQ: u64 = 334;
const SYS_GETTID: u64 = 186;
const SYS_BRK: u64 = 12;
const SYS_MMAP: u64 = 9;
const SYS_OPENAT: u64 = 257;
const SYS_NEWFSTATAT: u64 = 262;
const SYS_FORK: u64 = 57;
const SYS_EXECVE: u64 = 59;
const SYS_WAIT4: u64 = 61;
const SYS_PIPE: u64 = 22;
const SYS_GETCWD: u64 = 79;
const SYS_CHDIR: u64 = 80;
const SYS_DUP: u64 = 32;
const SYS_DUP2: u64 = 33;
const SYS_LSEEK: u64 = 8;
const SYS_MPROTECT: u64 = 10;
const SYS_MUNMAP: u64 = 11;
const SYS_UNAME: u64 = 63;
const SYS_GETDENTS64: u64 = 217;
const SYS_ARCH_PRCTL: u64 = 158;
const SYS_PRCTL: u64 = 157;
const SYS_SET_TID_ADDRESS: u64 = 218;
const SYS_SET_ROBUST_LIST: u64 = 273;
const SYS_GET_ROBUST_LIST: u64 = 274;
const SYS_FUTEX: u64 = 202;
const SYS_IOCTL: u64 = 16;
const SYS_RT_SIGACTION: u64 = 13;
const SYS_RT_SIGPROCMASK: u64 = 14;
const SYS_KILL: u64 = 62;
const SYS_TGKILL: u64 = 234;
const SYS_GETRANDOM: u64 = 318;
const SYS_MEMFD_CREATE: u64 = 319;
const SYS_FSYNC: u64 = 74;
const SYS_FDATASYNC: u64 = 75;
const SYS_SYNC: u64 = 162;
const SYS_CLONE: u64 = 56;
const SYS_EPOLL_WAIT: u64 = 232;
const SYS_EPOLL_CTL: u64 = 233;
const SYS_EPOLL_PWAIT: u64 = 281;
const SYS_SIGNALFD: u64 = 282;
const SYS_TIMERFD_CREATE: u64 = 283;
const SYS_EVENTFD: u64 = 284;
const SYS_SIGNALFD4: u64 = 289;
const SYS_EVENTFD2: u64 = 290;
const SYS_EPOLL_CREATE1: u64 = 291;
const SYS_TIMERFD_SETTIME: u64 = 86;
const SYS_TIMERFD_GETTIME: u64 = 87;
const SYS_SOCKET: u64 = 41;
const SYS_CONNECT: u64 = 42;
const SYS_ACCEPT: u64 = 43;
const SYS_SENDTO: u64 = 44;
const SYS_RECVFROM: u64 = 45;
// Linux x86-64 syscall numbers. These are distinct from sendto/recvfrom;
// returning ENOSYS is safer until msghdr/iovec handling is implemented.
const SYS_SENDMSG: u64 = 46;
const SYS_RECVMSG: u64 = 47;
const SYS_BIND: u64 = 49;
const SYS_LISTEN: u64 = 50;
const SYS_SETSOCKOPT: u64 = 54;
const SYS_GETSOCKOPT: u64 = 55;
const SYS_SOCKETPAIR: u64 = 53;
const SYS_ACCEPT4: u64 = 288;

/// Descripteurs fichiers — 3 emplacements réservés (stdin/stdout/stderr),
/// fd 3+ réservés aux fichiers du VFS. La table vive est celle du VFS
/// (`crate::vfs::OPEN_FILES`) : les syscalls l'utilisent en source de
/// vérité (CR-1).
const MAX_FD: usize = 64; // aligné sur VFS MAX_FILES (J4-D : eventfd/epoll/... consomment des fds)

/// Fournit `bcmp` pour le linker. LLVM génère des appels à `bcmp` pour
/// comparer des tranches `[u8]` ; dans un kernel no_std, l'implémentation
/// libc est absente. Implémentation manuelle.
#[no_mangle]
pub unsafe extern "C" fn bcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    for i in 0..n {
        if unsafe { *a.add(i) } != unsafe { *b.add(i) } {
            return 1;
        }
    }
    0
}

/// Syscall 0x1FF — "test done": déclenche le retour en anneau 0 via iretq.
/// Le handler modifie RCX (→ ring0_after_test) et R11 (→ RFLAGS),
/// puis syscall_entry utilise iretq au lieu de sysret.
const SYS_TEST_DONE: u64 = 0x1FF;

/* ------------------------------------------------------------ *
 * États de processus (J4)
 * ------------------------------------------------------------ */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcState {
    Running,
    Ready,
    Zombie,
}

#[derive(Clone, Copy)]
pub struct Process {
    pub pid: u64,
    pub ppid: u64,
    pub parent_task: usize,
    pub state: ProcState,
    pub exit_code: i64,
    pub task_id: usize,
}

/// Contexte userland suspendu (bloc GPR de syscall_entry, 15×u64).
/// `Some` = processus suspendu et reprenable (Ready ou Waiting).
#[derive(Clone, Copy)]
struct SavedCtx {
    gprs: [u64; 15],
    pid: u64,
}

static mut CTXS: [Option<SavedCtx>; task::MAX_TASKS] = [None; task::MAX_TASKS];
/// Piles userland par tâche (8 Kio chacune, 2 piles : parent relu via
/// execve ne fork qu'une fois dans nos sondes) : l'enfant fork reçoit
/// une copie de la pile du parent, sinon parent/enfant se corrompent
/// mutuellement l'adresse de retour (pile partagée, même CR3).
static mut USER_STACKS: [[u8; 8192]; 1] = [[0; 8192]; 1];
const MAX_USER_STACKS: usize = 1;
/// État par tâche userland : 0 Running, 1 Ready, 2 Waiting, 3 Zombie, 4 Free.
static mut TASK_STATE: [u8; task::MAX_TASKS] = [4; task::MAX_TASKS];
/// Switch coopératif demandé par wait4/exit, appliqué par handle_syscall
/// après l'écriture de RAX (usize::MAX = aucun).
static mut PENDING_SWITCH: usize = usize::MAX;
/// Ticks virtuels : incrémentés à chaque syscall (le timer IRQ ne
/// s'exécute pas en ring3, IF=0). Sert de base temps à timerfd.
static mut VTICKS: u64 = 0;
pub fn ko_ticks() -> u64 {
    let v = unsafe { VTICKS };
    let r = crate::irq::ticks();
    if v > r { v } else { r }
}

unsafe fn save_ctx(task_id: usize, pid: u64, gpr_ptr: u64) {
    if task_id >= task::MAX_TASKS {
        return;
    }
    let mut gprs = [0u64; 15];
    for i in 0..15 {
        gprs[i] = gpr(gpr_ptr, i * 8);
    }
    CTXS[task_id] = Some(SavedCtx { gprs, pid });
}

unsafe fn load_ctx(task_id: usize, gpr_ptr: u64) -> Option<u64> {
    if task_id >= task::MAX_TASKS {
        return None;
    }
    let ctx = CTXS[task_id].take()?;
    for i in 0..15 {
        set_gpr(gpr_ptr, i * 8, ctx.gprs[i]);
    }
    Some(ctx.pid)
}

unsafe fn find_ready(exclude: usize) -> Option<usize> {
    for i in 0..task::MAX_TASKS {
        if i != exclude && TASK_STATE[i] == 1 {
            if CTXS[i].is_some() {
                return Some(i);
            }
        }
    }
    None
}

static mut PROCESSES: [Option<Process>; 16] = [None; 16];
const MAX_PROCESSES: usize = 16;
#[link_section = ".data"]
static mut NEXT_PID: u64 = 1;
#[link_section = ".data"]
static mut CURRENT_PID: u64 = 1;
static mut CURRENT_CWD: [u8; 64] = [0; 64];
#[link_section = ".data"]
static mut CURRENT_EXE: [u8; 64] = [0; 64];

pub fn current_pid() -> u64 { unsafe { CURRENT_PID } }
pub fn current_exe_name() -> [u8; 64] { unsafe { CURRENT_EXE } }
pub unsafe fn set_current_exe(name: &[u8]) {
    CURRENT_EXE = [0; 64];
    let n = core::cmp::min(name.len(), 63);
    core::ptr::copy_nonoverlapping(name.as_ptr(), core::ptr::addr_of_mut!(CURRENT_EXE).cast::<u8>(), n);
}

/// Tâche du processus userland courant (0 = noyau principal).
///
/// Mis à jour par `run_initrd_elf` à l'enregistrement du processus, et
/// par `sys_fork` pour l'enfant. Sert à sauvegarder le contexte avant
/// un `fork`.
pub static mut USER_TASK_ID: usize = 0;

/* ------------------------------------------------------------ *
 * fork / execve / wait4 / pipe / mmap (J4)
 * ------------------------------------------------------------ */

/// sys_fork() — crée un processus enfant (copie du contexte courant).
///
/// L'enfant reprend exactement où le parent était : même bloc GPR, même
/// pile noyau, même interrupt frame. Seul RAX diffère (0 chez l'enfant,
/// PID chez le parent). L'enfant est inséré dans le scheduler et
/// reprendra sur sa propre pile lors du prochain tick.
fn sys_fork(gpr_ptr: u64) -> i64 {
    // Section critique (même race que run_initrd_elf) : create_task pose
    // un frame GPR noyau et is_user=false ; un tick entre create_task et
    // le marquage is_user=true pourrait élire une tâche à moitié
    // initialisée -> iretq avec CS=0 (#GP index 0).
    // 1. Créer une nouvelle tâche enfant dont le point d'entrée reçoit
    //    le pid et le contexte parent via les statiques ci-dessous.
    let child_task_id = unsafe { task::create_task(fork_child_entry, 2) };
    if child_task_id >= task::MAX_TASKS {
        unsafe { core::arch::asm!("sti") };
        return -12; // -ENOMEM
    }

    // 2. Allouer un PID.
    let pid = unsafe { alloc_pid() };
    if pid == 0 {
        unsafe { core::arch::asm!("sti") };
        return -12;
    }

    // 3. Enregistrer le processus (pid et parent_task pour wait4/exit).
    let parent_task = unsafe {
        if USER_TASK_ID != 0 { USER_TASK_ID } else { task::CURRENT }
    };
    let parent_pid = unsafe { CURRENT_PID };
    unsafe {
        PROCESSES[child_task_id] = Some(Process {
            pid,
            ppid: parent_pid,
            parent_task,
            state: ProcState::Ready,
            exit_code: 0,
            task_id: child_task_id,
        });
        TASK_STATE[child_task_id] = 1; // Ready
    }

    // 4. Copier le contexte userland du parent dans l'enfant : le bloc
    //    GPR de syscall_entry (15×u64, offsets i*8 — RAX=0, RCX=RIP,
    //    R11=RFLAGS, R15=user RSP). L'enfant reprend après le fork
    //    avec RAX=0 ; le parent continue avec RAX=pid.
    //    Pile séparée : la page de pile active est copiée dans
    //    USER_STACKS (espace noyau) puis mappée dans l'espace de
    //    l'enfant au même endroit virtuel.
    unsafe {
        let mut gprs = [0u64; 15];
        for i in 0..15 {
            gprs[i] = gpr(gpr_ptr, i * 8);
        }
        gprs[0] = 0; // RAX = 0 pour l'enfant

        let parent_rsp = gprs[14];
        const COPY: usize = 4096;
        let stack_top = 0x7ffffffff000u64;
        if parent_rsp >= stack_top {
            return -14; // -EFAULT
        }
        let copy_len = (stack_top - parent_rsp).min(COPY as u64) as usize;
        let page_va = parent_rsp & !0xFFF;
        let parent_root = task::TASKS[parent_task].pml4;
        let phys = crate::mm::paging::lookup_vaddr(parent_root, page_va);
        if phys == 0 {
            return -14; // -EFAULT
        }

        // Pile enfant : USER_STACKS (espace noyau), 2 pages.
        let slot = child_task_id % MAX_USER_STACKS;
        let child_base = core::ptr::addr_of_mut!(USER_STACKS[slot]).cast::<u8>() as u64;
        const HIGHER_HALF: u64 = 0xffff_8000_0000_0000;
        let stack_phys = child_base - HIGHER_HALF;
        let stack_user_top = 0x7ffffffff000u64;

        // Espace d'adressage propre pour l'enfant.
        let child_root = {
            let t = &mut task::TASKS[child_task_id];
            t.pml4 = crate::mm::paging::create_user_space();
            t.pml4
        };

        let kernel_root = crate::mm::paging::kernel_root();
        let cur_root = crate::mm::paging::current_root();
        if kernel_root != 0 && kernel_root != cur_root {
            crate::mm::paging::switch_to(kernel_root);
        }
        crate::mm::paging::map_page(page_va, phys, 0x67);
        let child_rsp = child_base + 8192 - copy_len as u64;
        core::ptr::copy_nonoverlapping(page_va as *const u8, child_rsp as *mut u8, copy_len);
        crate::mm::paging::unmap_page(page_va);

        crate::mm::paging::switch_to(child_root);
        crate::mm::paging::map_page(stack_user_top, stack_phys + 0x1000, 0x67);
        crate::mm::paging::map_page(stack_user_top - 0x1000, stack_phys, 0x67);
        crate::mm::paging::switch_to(kernel_root);
        // RSP utilisateur de l'enfant : fin de pile moins les octets copiés.
        gprs[14] = stack_user_top - copy_len as u64;

        CTXS[child_task_id] = Some(SavedCtx { gprs, pid });

        // Marquer la tâche enfant comme userland.
        {
            let child_task = &mut task::TASKS[child_task_id];
            child_task.is_user = true;
            child_task.priority = 2;
            child_task.age = 0;
        }
        // Dans le parent, RAX = pid de l'enfant.
        set_gpr(gpr_ptr, SYS_RAX, pid as u64);
    }

    // 5. Retourner le PID enfant au parent. (no sti; stub cli)
    pid as i64
}

/// Point d'entrée d'une tâche userland créée par le noyau (multitâche).
///
/// Charge l'espace d'adressage et la pile sauvegardés de la tâche,
/// puis reprend en annulaire 3 sur son frame iretq.
pub extern "C" fn user_task_entry() -> ! {
    unsafe {
        let task_id = task::CURRENT;
        let rsp = task::TASKS[task_id].saved_rsp;
        let root = task::TASKS[task_id].pml4;
        if root != 0 { crate::mm::paging::switch_to(root); }

        core::arch::asm!(
            "mov rsp, {0}",
            "jmp resume_ring3",
            in(reg) rsp,
            options(noreturn)
        );
    }
}

pub extern "C" fn fork_child_entry() -> ! {
    unsafe {
        let child_task_id = task::CURRENT;
        let tsk = &task::TASKS[child_task_id];
        let rsp = tsk.saved_rsp;
        let root = tsk.pml4;
        if root != 0 { crate::mm::paging::switch_to(root); }

        core::arch::asm!(
            "mov rsp, {0}",
            "jmp resume_ring3",
            in(reg) rsp,
            options(noreturn)
        );
    }
}

/// Entrée ring3 d'un processus (J4-C) : le frame iretq a déjà été posé
/// sur la pile utilisateur par `register_user_task`, on repart avec lui.
pub extern "C" fn ring3_entry() -> ! {
    unsafe {
        let child_task_id = task::CURRENT;
        let tsk = &task::TASKS[child_task_id];
        let rsp = tsk.saved_rsp;
        let root = tsk.pml4;
        if root != 0 { crate::mm::paging::switch_to(root); }

        core::arch::asm!(
            "mov rsp, {0}",
            "jmp resume_ring3",
            in(reg) rsp,
            options(noreturn)
        );
    }
}

/* ------------------------------------------------------------
 * Enregistrement du processus courant dans le scheduler (J4-C)
 *
 * Les processus userland tournent sur la pile du boot, pas dans une
 * tâche du scheduler. Pour que `fork` puisse copier un contexte, il
 * faut que le processus courant ait sa propre pile de tâche et son
 * propre frame d'interruption.
 * ------------------------------------------------------------ */

/// Enregistre le contexte du processus courant dans sa tâche.
///
/// Appelé depuis `handle_syscall` au moment où un `syscall` entre en
/// ring 0 : le bloc GPR du processus est alors disponible dans
/// `gpr_ptr`, et l'interrupt frame (qui contient le RIP et le RSP
/// utilisateur) se trouve juste au-dessus. On copie le tout dans la
/// pile de la tâche, afin que `fork` puisse cloner un contexte complet.
///
/// `task_id` doit être l'identifiant de la tâche du processus courant.
pub unsafe fn save_user_context(task_id: usize, gpr_ptr: u64) {
    if task_id >= task::MAX_TASKS {
        return;
    }

    // Le RIP utilisateur est dans RCX (offset 16), le RSP dans R15
    // (offset 112) — sauvegardés par `syscall` dans le bloc GPR.
    let user_rip = core::ptr::read_volatile((gpr_ptr + 16) as *const u64);
    let user_rsp = core::ptr::read_volatile((gpr_ptr + 112) as *const u64);

    let tsk = &mut task::TASKS[task_id];
    // Un contexte déjà sauvegardé au format IRQ par une préemption ne
    // doit pas être écrasé par un frame court (les deux se chevauchent).
    if tsk.irq_frame {
        return;
    }
    let stack_top = tsk.stack.as_ptr() as u64 + task::TASK_STACK_SIZE as u64;

    // Frame iretq en haut de pile : [rip][cs][rflags][rsp][ss].
    let rsp = stack_top - 40;
    let frame = rsp as *mut u64;
    core::ptr::write_volatile(frame.add(0), user_rip);   // rip
    core::ptr::write_volatile(frame.add(1), 0x33);       // cs = USER_CS|RPL3
    core::ptr::write_volatile(frame.add(2), 0x202);      // rflags = IF
    core::ptr::write_volatile(frame.add(3), user_rsp);   // rsp
    core::ptr::write_volatile(frame.add(4), 0x2b);       // ss = USER_DS|RPL3

    tsk.saved_rsp = rsp;
    tsk.is_user = true;
}

pub unsafe fn register_user_task(task_id: usize, user_rip: u64, user_rsp: u64) {
    // Un espace par tâche userland : les mappings ELF déjà posés dans
    // l'espace courant sont copiés, puis CR3 chargé avant le iretq.
    if crate::task::TASKS[task_id].pml4 == 0 {
        crate::task::TASKS[task_id].pml4 = crate::mm::paging::create_user_space();
    }
    let task = &mut task::TASKS[task_id];
    let stack_top = task.stack.as_ptr() as u64 + task::TASK_STACK_SIZE as u64;

    // Frame iretq en haut de pile : [rip][cs][rflags][rsp][ss].
    // iretq pop order (RIP, CS, RFLAGS, RSP, SS) :
    // offset 0 = rip, 8 = cs, 16 = rflags, 24 = rsp, 32 = ss.
    let rsp = stack_top - 40;
    let frame = rsp as *mut u64;
    core::ptr::write_volatile(frame.add(0), user_rip);   // rip
    core::ptr::write_volatile(frame.add(1), 0x33);       // cs = USER_CS|RPL3
    core::ptr::write_volatile(frame.add(2), 0x202);      // rflags = IF
    core::ptr::write_volatile(frame.add(3), user_rsp);   // rsp = ring-3 stack top
    core::ptr::write_volatile(frame.add(4), 0x2b);       // ss = USER_DS|RPL3

    task.saved_rsp = rsp;
    task.priority = 1;
    task.age = 0;
    task.is_user = true;
    task.irq_frame = false;
    TASK_STATE[task_id] = 0; // Running
    CTXS[task_id] = None;
}

/// Crée une tâche utilisateur prête à tourner, avec son propre espace
/// d'adressage, en chargeant un ELF depuis l'initrd. L'espace courant
/// est restauré avant le retour (utilisé au démarrage pour lancer
/// plusieurs processus avant de céder la main au premier).
pub unsafe fn spawn_user(name: &[u8], stack_base: u64) -> Option<usize> {
    let saved_root = crate::mm::paging::current_root();
    // Dès que le second utilisateur est créé, figer les workers noyau :
    // un tick tombant pendant le chargement ne doit pas planifier un
    // worker dont le frame serait repris depuis le futur shell.
    crate::task::USER_RUNNING = true;
    let space = crate::mm::paging::create_user_space();
    crate::mm::paging::switch_to(space);

    // Pile utilisateur propre : deux pages fraîches sous `stack_top`,
    // afin que le nouveau processus ne partage pas la pile du shell.
    for i in 0..2u64 {
        let pa = crate::mm::phys::alloc_page().expect("spawn_user: OOM stack") as u64;
        crate::mm::paging::map_page(
            stack_base - 8192 + i * 4096,
            pa,
            crate::mm::paging::PRESENT
                | crate::mm::paging::WRITABLE
                | crate::mm::paging::USER
                | crate::mm::paging::NOEXEC,
        );
    }

    let (entry, stack) = load_from_initrd(name, stack_base)?;
    // Entrée dédiée : reprend le frame iretq posé par register_user_task.
    let id = unsafe { crate::task::create_task(fork_child_entry, 2) };
    if id >= crate::task::MAX_TASKS {
        crate::mm::paging::switch_to(saved_root);
        return None;
    }
    crate::task::TASKS[id].pml4 = space;
    register_user_task(id, entry, stack);
    crate::mm::paging::switch_to(saved_root);
    Some(id)
}

/// Charge un ELF depuis l'initrd et retourne (entry, stack_top).
///
/// Si le binaire a un `PT_INTERP`, l'interpréteur est chargé à son tour
/// et c'est son point d'entrée qui est retourné (avec `AT_BASE` dans
/// l'auxv). Sinon, c'est le point d'entrée du binaire lui-même.
pub unsafe fn load_from_initrd(name: &[u8], stack_top: u64) -> Option<(u64, u64)> {
    let (data, size) = crate::initrd::find(name)?;
    let elf_data = core::slice::from_raw_parts(data, size);
    let elf_info = crate::elf::load_elf(elf_data)?;
    set_user_brk_base(elf_info.brk_base);

    // Interpréteur : charger ld-musl et démarrer sur son entrée.
    if elf_info.interp_name_len > 0 {
        let interp_name = &elf_info.interp_name[..elf_info.interp_name_len];
        let (idata, isize) = crate::initrd::find(interp_name)?;
        let idata_slice = core::slice::from_raw_parts(idata, isize);
        let interp_info = crate::elf::load_elf(idata_slice)?;

        // Base de l'interpréteur = premier segment LOAD.
        let interp_base = interp_info.load_base;
        let sp = crate::elf::build_stack(stack_top, 4, name_str(name), &elf_info, interp_base);
        return Some((interp_info.entry, sp));
    }

    // Binaire statique : on démarre directement sur son entrée.
    let sp = crate::elf::build_stack(stack_top, 4, name_str(name), &elf_info, 0);
    Some((elf_info.entry, sp))
}

/// Convertit un nom d'initrd en `&str` (NUL-terminé ou non).
fn name_str(name: &[u8]) -> &str {
    core::str::from_utf8(name).unwrap_or("<inv>")
}

/// sys_execve(filename, argv, envp) — remplace le processus courant
/// par un nouveau programme ELF.
fn sys_execve(filename: u64, _argv: u64, _envp: u64) -> i64 {
    // 1. Lire le nom de fichier depuis l'espace utilisateur.
    let name = match unsafe { read_user_str(filename) } {
        Some(name) => name,
        None => return -14,
    };
    let len = name.iter().position(|&b| b == 0).unwrap_or(64);
    let name_slice = &name[..len];
    crate::console::print(format_args!(
        "sys_execve: name={:?} len={}\n",
        core::str::from_utf8(name_slice).unwrap_or("<inv>"),
        len
    ));

    unsafe { set_current_exe(name_slice) };
    // 2. Charger le programme (et son interpréteur le cas échéant).
    let (entry, stack_top) = match unsafe { load_from_initrd(name_slice, 0x100_0000) } {
        Some(v) => v,
        None => return -8, // -ENOEXEC
    };

    // J4-C : execve remplace l'image — invalider tout contexte suspendu
    // du processus courant (il repart à entry, RAX/registres frais).
    let cur = unsafe {
        let cur = if USER_TASK_ID != 0 { USER_TASK_ID } else { task::CURRENT };
        if cur < task::MAX_TASKS {
            CTXS[cur] = None;
            TASK_STATE[cur] = 0;
        }
        cur
    };

    // Le frame iretq doit être reconstruit pour la NOUVELLE image :
    // sans cela, resume_ring3 reprend sur le RIP du shell après son
    // syscall execve, et le programme chargé ne démarre jamais.
    unsafe { register_user_task(cur, entry, stack_top) };

    // Reprise en anneau 3 sur le frame du nouveau programme.
    unsafe {
        let root = crate::task::TASKS[cur].pml4;
        if root != 0 { crate::mm::paging::switch_to(root); }
        core::arch::asm!(
            "mov rsp, {0}",
            "jmp resume_ring3",
            in(reg) crate::task::TASKS[cur].saved_rsp,
            options(noreturn)
        );
    }
}

/// sys_wait4(pid, wstatus, options) — attend la fin d'un enfant.
///
/// `pid = -1` : n'importe quel enfant. `pid > 0` : un enfant précis.
/// `wstatus` peut être NULL. Retourne le PID de l'enfant terminé, ou
/// -errno (-ECHILD si aucun enfant zombie).
fn sys_wait4(pid: i64, wstatus: u64, _options: u64) -> i64 {
    // Signature à tâche : sys_wait4 ne connaît pas gpr_ptr, donc le switch
    // coopératif vers l'enfant est demandé via PENDING_SWITCH et exécuté
    // par handle_syscall après l'écriture de RAX (voir plus bas).
    // Ici on choisit seulement la cible.
    let current_pid = unsafe { CURRENT_PID };

    // 1) Enfant déjà zombie -> retour immédiat (pid réel, pas task_id).
    let target: Option<usize> = unsafe {
        let mut found = None;
        for i in 0..MAX_PROCESSES {
            if let Some(proc) = PROCESSES[i] {
                if proc.ppid == current_pid && proc.state == ProcState::Zombie
                    && (pid == -1 || proc.pid as i64 == pid)
                {
                    found = Some(i);
                    break;
                }
            }
        }
        found
    };

    if let Some(i) = target {
        let proc = unsafe { PROCESSES[i] }.unwrap();
        if wstatus != 0 && user_buf_writable(wstatus, 4) {
            unsafe {
                let code = (proc.exit_code as i32) << 8;
                core::ptr::write_volatile(wstatus as *mut i32, code);
            }
        }
        unsafe {
            PROCESSES[i] = None;
            // Nettoyage de la tâche enfant : sinon le scheduler / le
            // chemin de sortie (pf_test) peut encore la voir zombie
            // avec un contexte périmé (#DF après la sortie du parent).
            let task_id = proc.task_id;
            TASK_STATE[task_id] = 0;
            CTXS[task_id] = None;
        }
        return proc.pid as i64;
    }

    // 2) Enfant Ready -> switch coopératif vers lui (demandé à handle).
    unsafe {
        let cur_task = if USER_TASK_ID != 0 { USER_TASK_ID } else { task::CURRENT };
        for i in 0..task::MAX_TASKS {
            if TASK_STATE[i] == 1 && CTXS[i].is_some() {
                let child_pid = CTXS[i].as_ref().unwrap().pid;
                // L'enfant doit être un enfant du courant.
                let processes = core::slice::from_raw_parts(
                    core::ptr::addr_of!(PROCESSES).cast::<Option<Process>>(),
                    MAX_PROCESSES,
                );
                let is_child = processes.iter().any(|p| matches!(p, Some(pr) if pr.task_id == i && pr.ppid == current_pid));
                if is_child && (pid == -1 || child_pid as i64 == pid) {
                    PENDING_SWITCH = i;
                    TASK_STATE[cur_task] = 2; // Waiting
                    return 0; // placeholder ; child RAX=0 (fork) à la reprise
                }
            }
        }
    }
    -10 // -ECHILD
}

/// sys_pipe(fildes) — crée un pipe anonyme.
/// fildes pointe vers un tableau de 2 entiers (read_fd, write_fd).
fn sys_pipe(fildes: u64) -> i64 {
    if !user_buf_writable(fildes, 8) { return -14; }
    match unsafe { crate::vfs::pipe() } {
        Some((read_fd, write_fd)) => {
            unsafe {
                core::ptr::write_volatile(fildes as *mut u32, read_fd as u32);
                core::ptr::write_volatile((fildes + 4) as *mut u32, write_fd as u32);
            }
            0
        }
        None => -28, // -ENOSPC
    }
}

/// sys_mmap(addr, length, prot, flags, fd, offset) — projette de la mémoire.
///
/// J4-A : gère `MAP_ANONYMOUS` (fd=-1) et `MAP_PRIVATE`. Si `addr` est 0,
/// choisit une adresse libre dans l'espace utilisateur (à partir de
/// `MMAP_BASE`). Sinon mappe à l'adresse demandée (sans garantie
/// `MAP_FIXED` : on vérifie que la page est libre).
///
/// Protéctions : `PROT_READ`/`PROT_WRITE`/`PROT_EXEC` → drapeaux de page.
fn sys_mmap(addr: u64, length: u64, prot: u64, flags: u64, fd: i64, offset: u64) -> i64 {
    if length == 0 {
        return -22; // -EINVAL
    }

    // MAP_ANONYMOUS = 0x20 ; MAP_PRIVATE = 0x02.
    const MAP_PRIVATE: u64 = 0x02;
    const MAP_ANONYMOUS: u64 = 0x20;
    const MAP_FIXED: u64 = 0x10;

    let _ = MAP_PRIVATE; // accepté, pas de COW à ce stade

    // Adresse de base de l'espace mmap utilisateur (au-dessus du tas).
    const MMAP_BASE: u64 = 0x0000_2000_0000_0000;
    /// Prochain bloc mmap (les appels successifs ne doivent pas se
    /// superposer : BusyBox `ls` en demande plusieurs).
    static mut MMAP_NEXT: u64 = MMAP_BASE;

    let rounded_len = match length.checked_add(0xFFF) {
        Some(value) => value & !0xFFF,
        None => return -22,
    };
    let num_pages = rounded_len / 0x1000;

    // Choisir l'adresse de départ.
    let base = if addr != 0 {
        // MAP_FIXED : l'appelant exige cette adresse.
        if flags & MAP_FIXED == 0 {
            // Sans MAP_FIXED, on mappe à l'adresse demandée seulement si
            // elle est libre ; sinon on choisit une adresse au-dessus.
            let mut free = true;
            for i in 0..num_pages {
                if unsafe { crate::mm::paging::translate(addr + i * 0x1000) }.is_some() {
                    free = false;
                    break;
                }
            }
            if free { addr } else { MMAP_BASE }
        } else {
            addr
        }
    } else {
        unsafe { MMAP_NEXT }
    };

    let map_len = match num_pages.checked_mul(0x1000) {
        Some(value) => value,
        None => return -22,
    };
    if base >= USER_SPACE_TOP || map_len > USER_SPACE_TOP - base {
        return -22;
    }
    if base == unsafe { MMAP_NEXT } {
        unsafe { MMAP_NEXT = base + map_len + 0x1000 }; // page de garde incluse
    }

    // Allouer et mapper chaque page.
    let mut flags_page = crate::mm::paging::PRESENT;
    if prot & 0x2 != 0 {
        flags_page |= crate::mm::paging::WRITABLE;
    }
    if prot & 0x1 == 0 {
        flags_page |= crate::mm::paging::NOEXEC;
    }
    // L'espace utilisateur doit être accessible en ring 3.
    flags_page |= crate::mm::paging::USER;

    // Une page de garde : musl/BusyBox écrit parfois quelques octets
    // au-delà de la taille demandée (memset SSE aligné sur 16 octets).
    let alloc_pages = num_pages + 1;
    let mut paddrs: [u64; 64] = [0; 64];
    if alloc_pages > paddrs.len() as u64 {
        return -12; // -ENOMEM : zone trop grande pour ce stade
    }

    for i in 0..alloc_pages {
        let paddr = match crate::mm::phys::alloc_page() {
            Some(p) => p as u64,
            None => {
                // Libérer les pages déjà allouées.
                for j in 0..i {
                    crate::mm::phys::free_page(paddrs[j as usize] as usize);
                }
                return -12; // -ENOMEM
            }
        };
        // MAP_ANONYMOUS doit exposer des pages initialisées à zéro, comme
        // Linux; sinon un userland voit des données résiduelles du noyau.
        unsafe {
            core::ptr::write_bytes(
                (paddr + crate::mm::paging::HIGHER_HALF) as *mut u8,
                0,
                0x1000,
            );
        }
        paddrs[i as usize] = paddr;
    }

    for i in 0..alloc_pages {
        let vaddr = base + i * 0x1000;
        unsafe {
            crate::mm::paging::map_page(vaddr, paddrs[i as usize], flags_page);
        }
    }

    // Si une fd est fournie (sans MAP_ANONYMOUS), copier le contenu du
    // fichier à l'offset demandé. À ce stade, seuls les fichiers initrd
    // sont lisibles : on copie depuis l'inode.
    if fd >= 0 && flags & MAP_ANONYMOUS == 0 {
        if let Some((data, size)) = unsafe { crate::vfs::read_fd_all(fd as usize) } {
            let src_off = offset as usize;
            if src_off < size {
                let n = core::cmp::min(size - src_off, (num_pages * 0x1000) as usize);
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        data.add(src_off),
                        base as *mut u8,
                        n,
                    );
                }
            }
        }
    }

    base as i64
}

/* ------------------------------------------------------------ *
 * Helpers processus
 * ------------------------------------------------------------ */

unsafe fn alloc_pid() -> u64 {
    let pid = NEXT_PID;
    NEXT_PID += 1;
    pid
}

/* ------------------------------------------------------------
 * MSR read/write primitives (wrmsr/rdmsr)
 * ------------------------------------------------------------ */

/// Écrit `value` dans le MSR `msr`.
///
/// # Sécurité
///
/// Appel privilégié (CPL 0). Le code doit savoir que le MSR est valide
/// pour le CPU cible.
unsafe fn wrmsr(msr: u32, value: u64) {
    let low = value as u32;
    let high = (value >> 32) as u32;
    asm!(
        "wrmsr",
        in("ecx") msr,
        in("eax") low,
        in("edx") high,
        options(nostack, preserves_flags)
    );
}

/// Lit la valeur du MSR `msr`.
///
/// # Sécurité
///
/// Appel privilégié (CPL 0).
#[allow(dead_code)]
unsafe fn rdmsr(msr: u32) -> u64 {
    let low: u32;
    let high: u32;
    asm!(
        "rdmsr",
        in("ecx") msr,
        out("eax") low,
        out("edx") high,
        options(nostack, preserves_flags)
    );
    (low as u64) | ((high as u64) << 32)
}

/* ------------------------------------------------------------
 * Initialisation des MSRs — appelée une fois depuis kernel_main.
 * ------------------------------------------------------------ */

/// Initialise les MSRs pour `syscall`/`sysret` :
///   - IA32_EFER.SCE  : active l'instruction `syscall`
///   - IA32_STAR      : encode CS/SS noyau (0x08/0x10) et utilisateur (0x28/0x30)
///   - IA32_LSTAR     : pointe sur `syscall_entry` (isr.s)
///   - IA32_FMASK     : masque IF|TF afin que le handler s'exécute avec
///                     interruptions désactivées
///
/// # Sécurité
///
/// MSR write privileged — CPL 0 obligatoire.
pub unsafe fn init() {
    // On QEMU 8.x TCG, writing IA32_EFER (even the same value) invalidates
    // the QEMU-internal cache of the syscall MSRs (STAR/LSTART/FMASK).
    // Writing EFER.SCE FIRST, then STAR/LSTART/FMASK AFTER, ensures the
    // cache is populated after invalidation so both rdmsr reads and the
    // `syscall` instruction see correct values.
    let efer = rdmsr(MSR_EFER);

    // IA32_EFER : activer SCE (bit 0) — BEFORE les autres MSRs.
    wrmsr(MSR_EFER, efer | EFR_SCE);

    // IA32_STAR : la base de SYSRET est dans [63:48] (CS=base+16,
    // SS=base+8). Les champs bas sont conservés pour compatibilité avec
    // l'implémentation SYSCALL de QEMU utilisée par le projet.
    let star: u64 = (STAR_SYSRET_BASE << 48)
        | (STAR_KERNEL_CS << 32)
        | (STAR_USER_CS << 16)
        | (STAR_USER_SS);
    wrmsr(MSR_STAR, star);

    // IA32_LSTAR : entry point du handler syscall.
    let lstar: u64 = syscall_entry as *const () as u64;
    wrmsr(MSR_LSTAR, lstar);

    // IA32_FMASK : bits RFLAGS à effacer par syscall (IF|TF).
    wrmsr(MSR_FMASK, FMASK);
}

// Pointeur vers le stub d'entrée en assembleur (isr.s).

extern "C" {
    fn syscall_entry();
}

// Drapeau global defini dans isr.s -- mis a 1 par handle_syscall
// pour que syscall_entry utilise iretq au lieu de sysret (retour R0).
extern "C" {
    static mut SYSCALL_TEST_DONE: u8;
    static mut EXIT_REQUESTED: u8;
}

// Fonction entree en anneau 0 apres le test syscall (J3.2).
// Definie dans main.rs, appelee via iretq deparis syscall_entry.
extern "C" {
    fn ring0_after_test();
    fn pf_test();
}

/* ------------------------------------------------------------
 * Layout du bloc GPR pour le handler syscall
 *
 * Le bloc est identique à celui de irq_common (15 × u64, 120 octets),
 * poussé par syscall_entry dans le même ordre : r15 → rax.
 *
 *   offset 0  : rax  (syscall number / return value)
 *   offset 8  : rbx
 *   offset 16 : rcx  (user RIP, saved by syscall)
 *   offset 24 : rdx  (arg3)
 *   offset 32 : rsi  (arg2)
 *   offset 40 : rdi  (arg1)
 *   offset 48 : rbp
 *   offset 56 : r8   (arg5)
 *   offset 64 : r9   (arg6)
 *   offset 72 : r10  (arg4)
 *   offset 80 : r11  (user RFLAGS, saved by syscall)
 *   offset 88 : r12
 *   offset 96 : r13
 *   offset 104: r14
 *   offset 112: r15
 * ------------------------------------------------------------ */

/// Lit un registre sauvegardé dans le bloc GPR.
unsafe fn gpr(gpr_ptr: u64, offset: usize) -> u64 {
    core::ptr::read_volatile((gpr_ptr + offset as u64) as *const u64)
}

/// Écrit une valeur dans un registre sauvegardé.
unsafe fn set_gpr(gpr_ptr: u64, offset: usize, value: u64) {
    core::ptr::write_volatile((gpr_ptr + offset as u64) as *mut u64, value);
}

/// Offsets dans le bloc GPR (doivent correspondre à l'ordre de push en ASM).
const SYS_RAX: usize = 0;
#[allow(dead_code)]
const SYS_RCX: usize = 16;  // user RIP (saved by syscall)
const SYS_RDX: usize = 24;  // arg3
const SYS_RSI: usize = 32;  // arg2
const SYS_RDI: usize = 40;  // arg1
#[allow(dead_code)]
const SYS_R8: usize = 56;   // arg5
#[allow(dead_code)]
const SYS_R9: usize = 64;   // arg6
#[allow(dead_code)]
const SYS_R10: usize = 72;  // arg4
#[allow(dead_code)]
const SYS_R11: usize = 80;  // user RFLAGS (saved by syscall)

/* ------------------------------------------------------------
 * Syscalls
 * ------------------------------------------------------------ */

/* ------------------------------------------------------------
 * Helpers user <-> kernel
 * ------------------------------------------------------------ */

/// Limite supérieure des buffers utilisateurs acceptés par les
/// syscalls (espace utilisateur "utilisé" du noyau : programmes ring3
/// en dessous de 4 GiB). Tout buffer dépassant cette frontière est
/// considéré comme invalide (-EFAULT) — CR-3.

/// Limite haute de l'espace utilisateur (au-delà : noyau).
///
/// L'espace utilisateur s'étend de 0 à `USER_SPACE_TOP` ; au-delà, les
/// adresses appartiennent au noyau (higher-half). Les buffers
/// utilisateurs doivent rester sous cette limite.
const USER_SPACE_TOP: u64 = 0x0000_8000_0000_0000;
const USER_BRK_BASE_DEFAULT: u64 = 0x7001_0000;
static mut USER_BRK_BASE: u64 = USER_BRK_BASE_DEFAULT;
static mut USER_BRK: u64 = USER_BRK_BASE_DEFAULT;
static mut USER_BRK_MAPPED: u64 = USER_BRK_BASE_DEFAULT;

/// Initialise la base du brk pour un nouveau programme : c'est la fin
/// des segments LOAD (dont le TLS/BSS), alignée page. Sans cela, le
/// heap pouvait chevaucher le TLS (canary de pile corrompu).
pub fn set_user_brk_base(base: u64) {
    // Le heap doit démarrer au-dessus du TLS/TCB alloué par la libc
    // (souvent base+0x380) et au-dessus des segments LOAD : un base
    // calculé sur le PT_LOAD seul peut laisser le heap chevaucher le TLS.
    let base = core::cmp::max(base, 0x7001_0000);
    unsafe {
        USER_BRK_BASE = base;
        USER_BRK = base;
        USER_BRK_MAPPED = base;
    }
}

/// Vérifie qu'un buffer `[addr, addr + len)` est entièrement dans
/// l'espace utilisateur. Renvoie false si le pointeur est invalide ou
/// si l'addition overflow (checked_add).
fn user_buf_ok(addr: u64, len: u64) -> bool {
    user_buf_ok_mode(addr, len, false)
}

fn user_buf_writable(addr: u64, len: u64) -> bool {
    user_buf_ok_mode(addr, len, true)
}

fn user_buf_ok_mode(addr: u64, len: u64, write: bool) -> bool {
    let end = match addr.checked_add(len) {
        Some(end) if end <= USER_SPACE_TOP => end,
        _ => return false,
    };
    if len == 0 { return true; }
    let mut page = addr & !0xFFF;
    let last = (end - 1) & !0xFFF;
    loop {
        if !unsafe { crate::mm::paging::user_accessible(page, write) } { return false; }
        if page == last { return true; }
        page = match page.checked_add(0x1000) {
            Some(next) => next,
            None => return false,
        };
    }
}

/// sys_write(fd, buf, count) — écrit sur le port série pour fd=1.
///
/// # Sécurité
///
/// `buf` provient de l'anneau 3 : on vérifie qu'il est dans l'espace
/// utilisateur avant toute lecture noyau. Le descripteur est résolu via
/// le VFS (source de vérité des fds — CR-1) : fd=1 pointe sur /dev/tty,
/// qui écrit sur le port série.
fn sys_write(fd: u64, buf: u64, count: u64) -> i64 {
    if fd as usize >= MAX_FD {
        return -9; // -EBADF
    }
    if !user_buf_ok(buf, count) {
        return -14; // -EFAULT : buffer hors de l'espace utilisateur
    }
    unsafe {
        let n = crate::vfs::write(fd as usize, buf as *const u8, count as usize);
        n.map(|v| v as i64).unwrap_or(-9)
    }
}

/// sys_read(fd, buf, count) — lit depuis un descripteur ouvert.
///
/// Délègue à `vfs::read`, qui appelle le pilote approprié selon le
/// descripteur. Pour fd=0 (TTY), `dev_tty_read` lit sur le port série
/// et bloque tant qu'aucun octet n'est disponible.
/// `writev(fd, iov, iovcnt)` — écriture vectorisée utilisée par le
/// stdio de BusyBox (`ls` notamment).
fn sys_writev(fd: u64, iov: u64, iovcnt: u64) -> i64 {
    if iovcnt == 0 || iovcnt > 16 {
        return if iovcnt == 0 { 0 } else { -22 };
    }
    if !user_buf_ok(iov, iovcnt * 16) {
        return -14; // -EFAULT
    }
    let mut done = 0usize;
    for i in 0..iovcnt as usize {
        let base = unsafe { core::ptr::read_volatile((iov + i as u64 * 16) as *const u64) };
        let len = unsafe { core::ptr::read_volatile((iov + i as u64 * 16 + 8) as *const u64) };
        if len == 0 { continue; }
        if !user_buf_ok(base, len) { return -14; }
        match unsafe { crate::vfs::write(fd as usize, base as *const u8, len as usize) } {
            Ok(n) => done += n,
            Err(e) => return e,
        }
    }
    done as i64
}

/// Copie fichier → fd sans buffer utilisateur (BusyBox `cat` utilise
/// `sendfile` quand la sortie est un tty).
fn sys_sendfile(out_fd: u64, in_fd: u64, offset: u64, count: u64) -> i64 {
    if out_fd as usize >= MAX_FD || in_fd as usize >= MAX_FD {
        return -9; // -EBADF
    }
    let _ = offset; // offset NULL : on avance le curseur du fd d'entrée
    static mut BUF: [u8; 4096] = [0; 4096];
    let target = count as usize;
    let mut done = 0usize;
    while done < target {
        let want = core::cmp::min(4096, target - done);
        let n = match unsafe {
            crate::vfs::read(in_fd as usize, core::ptr::addr_of_mut!(BUF).cast::<u8>(), want)
        } {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => return e,
        };
        match unsafe {
            crate::vfs::write(out_fd as usize, core::ptr::addr_of!(BUF).cast::<u8>(), n)
        } {
            Ok(m) => done += m,
            Err(e) => return e,
        }
    }
    done as i64
}

fn sys_read(fd: u64, buf: u64, count: u64) -> i64 {
    let idx = fd as usize;
    if idx >= MAX_FD {
        return -9; // -EBADF
    }
    if !user_buf_writable(buf, count) {
        return -14; // -EFAULT : buffer hors de l'espace utilisateur
    }
    unsafe {
        let n = crate::vfs::read(idx, buf as *mut u8, count as usize);
        // W5 : propager le errno plutot que de tout replier en -EBADF.
        match n {
            Ok(v) => v as i64,
            Err(e) => e,
        }
    }
}

/// sys_close(fd) — ferme un descripteur fichier.
/// Pour fd < 3 (stdin/stdout/stderr), renvoie -EBADF.
/// Sinon ferme via le VFS (source de vérité des fds — CR-1).
fn sys_close(fd: u64) -> i64 {
    if fd < 3 {
        -9 // -EBADF
    } else if fd as usize >= MAX_FD {
        -9 // -EBADF
    } else {
        unsafe { crate::vfs::close(fd as usize) };
        0
    }
}

/// sys_brk(addr) — définit ou interroge le point d'ancre du tas (heap).
///
/// addr=0 : renvoie l'adresse courante. Les pages sont allouées à la demande
/// et mappées user/RW/NX; le break ne peut dépasser l'espace utilisateur.
fn sys_brk(addr: u64) -> i64 {
    unsafe {
        if addr == 0 {
            return USER_BRK as i64;
        }
        if addr < USER_BRK_BASE || addr > USER_SPACE_TOP {
            return USER_BRK as i64;
        }

        if addr > USER_BRK_MAPPED {
            let map_start = (USER_BRK_MAPPED + 0xFFF) & !0xFFF;
            let map_end = (addr + 0xFFF) & !0xFFF;
            let mut va = map_start;
            while va < map_end {
                let pa = match crate::mm::phys::alloc_page() {
                    Some(page) => page as u64,
                    None => return USER_BRK as i64,
                };
                core::ptr::write_bytes(
                    (pa + crate::mm::paging::HIGHER_HALF) as *mut u8,
                    0,
                    4096,
                );
                crate::mm::paging::map_page(
                    va,
                    pa,
                    crate::mm::paging::PRESENT
                        | crate::mm::paging::WRITABLE
                        | crate::mm::paging::USER
                        | crate::mm::paging::NOEXEC,
                );
                va += 4096;
                USER_BRK_MAPPED = va;
            }
        }
        USER_BRK = addr;
        USER_BRK as i64
    }
}

/// sys_lseek(fd, offset, whence) — repositionne le curseur d'un fd.
fn sys_lseek(fd: u64, offset: i64, whence: u32) -> i64 {
    if fd as usize >= MAX_FD {
        return -9; // -EBADF
    }
    match unsafe { crate::vfs::lseek(fd as usize, offset, whence) } {
        Ok(pos) => pos,
        Err(e) => e,
    }
}

/// sys_mprotect(addr, len, prot) — change les protections d'une zone.
///
/// Version J4-A : applique les drapeaux `PRESENT`/`WRITABLE`/`NOEXEC`
/// sur les pages de la zone. `PROT_READ` seul retire `WRITABLE`.
fn sys_mprotect(addr: u64, len: u64, prot: u64) -> i64 {
    if addr == 0 || len == 0 {
        return -22; // -EINVAL
    }
    if addr % 0x1000 != 0 {
        return -22; // -EINVAL : addr doit être aligné page
    }
    if !user_buf_ok(addr, len) {
        return -14; // -EFAULT
    }

    let num_pages = ((len + 0xFFF) & !0xFFF) / 0x1000;
    // mprotect ne doit jamais supprimer le droit U/S requis à toutes les
    // pages du processus, y compris lorsqu'il ne change que PROT_READ.
    let mut flags = crate::mm::paging::PRESENT | crate::mm::paging::USER;
    if prot & 0x2 != 0 {
        flags |= crate::mm::paging::WRITABLE;
    }
    if prot & 0x1 == 0 {
        flags |= crate::mm::paging::NOEXEC;
    }

    for i in 0..num_pages {
        let vaddr = addr + i * 0x1000;
        // On ne peut pas changer les drapeaux d'une page sans connaître
        // son adresse physique : on lit l'entrée existante.
        let paddr = match unsafe { crate::mm::paging::translate(vaddr) } {
            Some(p) => p,
            None => return -12, // -ENOMEM : page absente
        };
        unsafe { crate::mm::paging::map_page(vaddr, paddr, flags) };
    }
    0
}

/// sys_munmap(addr, len) — libère une zone mappée.
fn sys_munmap(addr: u64, len: u64) -> i64 {
    if addr == 0 || len == 0 || addr % 0x1000 != 0 {
        return -22; // -EINVAL
    }
    if !user_buf_ok(addr, len) {
        return -14; // -EFAULT
    }

    let num_pages = ((len + 0xFFF) & !0xFFF) / 0x1000;
    for i in 0..num_pages {
        let vaddr = addr + i * 0x1000;
        if let Some(paddr) = unsafe { crate::mm::paging::translate(vaddr) } {
            unsafe {
                crate::mm::paging::unmap_page(vaddr);
                crate::mm::phys::free_page(paddr as usize);
            }
        }
    }
    0
}

/// sys_uname(buf) — remplit une structure `struct utsname` (6 × 65 octets).
///
/// Layout Linux x86-64 : sysname, nodename, release, version, machine,
/// domainname — chacun 65 octets, NUL-terminés.
fn sys_uname(buf: u64) -> i64 {
    if !user_buf_writable(buf, 390) {
        return -14; // -EFAULT
    }

    let fields: [&[u8]; 6] = [
        b"XILI",          // sysname
        b"xili",          // nodename
        b"0.1.0",         // release
        b"#1",            // version
        b"x86_64",        // machine
        b"(none)",        // domainname
    ];

    unsafe {
        core::ptr::write_bytes(buf as *mut u8, 0, 390);
        for (i, field) in fields.iter().enumerate() {
            let dst = (buf as *mut u8).add(i * 65);
            core::ptr::copy_nonoverlapping(field.as_ptr(), dst, field.len().min(64));
        }
    }
    0
}

/// sys_arch_prctl(code, addr) — manipule les registres FS/GS de l'utilisateur.
///
/// ARCH_SET_FS (0x1002) : écrit MSR_FS_BASE.
/// ARCH_GET_FS (0x1003) : lit MSR_FS_BASE.
/// ARCH_SET_GS (0x1001) : écrit MSR_GS_BASE.
/// ARCH_GET_GS (0x1004) : lit MSR_GS_BASE.
const ARCH_SET_GS: u64 = 0x1001;
const ARCH_SET_FS: u64 = 0x1002;
const ARCH_GET_FS: u64 = 0x1003;
const ARCH_GET_GS: u64 = 0x1004;

fn sys_arch_prctl(code: u64, addr: u64) -> i64 {
    match code {
        ARCH_SET_FS => {
            unsafe { wrmsr(0xC000_0100, addr) };
            0
        }
        ARCH_GET_FS => {
            if addr == 0 || !user_buf_writable(addr, 8) {
                return -14; // -EFAULT
            }
            let val = unsafe { rdmsr(0xC000_0100) };
            unsafe { core::ptr::write_volatile(addr as *mut u64, val) };
            0
        }
        ARCH_SET_GS => {
            unsafe { wrmsr(0xC000_0101, addr) };
            0
        }
        ARCH_GET_GS => {
            if addr == 0 || !user_buf_ok(addr, 8) {
                return -14;
            }
            let val = unsafe { rdmsr(0xC000_0101) };
            unsafe { core::ptr::write_volatile(addr as *mut u64, val) };
            0
        }
        _ => -22, // -EINVAL
    }
}

/// sys_prctl(option, arg2, arg3, arg4, arg5) — contrôle de processus.
fn sys_prctl(option: u64, arg2: u64, _arg3: u64, _arg4: u64, _arg5: u64) -> i64 {
    match option {
        15 => {
            // PR_SET_NAME : fixe le nom du thread (16 octets max).
            if arg2 == 0 || !user_buf_writable(arg2, 16) {
                return -14; // -EFAULT
            }
            0
        }
        16 => {
            // PR_GET_NAME : lit le nom du thread.
            if arg2 == 0 || !user_buf_writable(arg2, 16) {
                return -14;
            }
            unsafe { core::ptr::write_bytes(arg2 as *mut u8, 0, 16) };
            0
        }
        1 => 0, // PR_CAPBSET_READ (stub)
        2 => 0, // PR_CAPBSET_DROP (stub)
        3 => 0, // PR_SET_KEEPCAPS (stub)
        4 => 0, // PR_GET_KEEPCAPS (stub)
        _ => 0, // accepter silencieusement les autres
    }
}

/// sys_set_tid_address(tidptr) — enregistre l'adresse clear_child_tid.
fn sys_set_tid_address(tidptr: u64) -> i64 {
    // On stocke l'adresse (non utilisée pour l'instant, pas de threads).
    // Retourne le TID (= PID en modèle mono-tâche).
    let _ = tidptr;
    current_pid() as i64
}

/// sys_set_robust_list(head, len) — enregistre la liste robuste de futex.
fn sys_set_robust_list(_head: u64, _len: u64) -> i64 {
    0 // accepté sans effet
}

/// sys_get_robust_list(pid, head_ptr, len_ptr) — lit la liste robuste.
fn sys_get_robust_list(_pid: i64, head_ptr: u64, len_ptr: u64) -> i64 {
    if head_ptr != 0 && user_buf_writable(head_ptr, 8) {
        unsafe { core::ptr::write_volatile(head_ptr as *mut u64, 0) };
    }
    if len_ptr != 0 && user_buf_writable(len_ptr, 8) {
        unsafe { core::ptr::write_volatile(len_ptr as *mut u64, 0) };
    }
    0
}
/// sys_getdents64(fd, buf, count) — lit des entrées de répertoire.
fn sys_getdents64(fd: u64, buf: u64, count: u64) -> i64 {
    if fd as usize >= MAX_FD {
        return -9; // -EBADF
    }
    if !user_buf_writable(buf, count) {
        return -14; // -EFAULT
    }
    match unsafe { crate::vfs::getdents64(fd as usize, buf as *mut u8, count as usize) } {
        Ok(n) => n as i64,
        Err(e) => e,
    }
}

/* ------------------------------------------------------------
 * futex — verrou userspace (J4-B)
 *
 * Opérations minimales pour musl :
 *   FUTEX_WAIT (0)      : dort si *uaddr == val
 *   FUTEX_WAKE (1)      : réveille jusqu'à val attentes
 *   FUTEX_WAIT_BITSET (9)  : idem WAIT avec masque de bits
 *   FUTEX_WAKE_BITSET (10) : idem WAKE avec masque de bits
 *
 * Le noyau est mono-tâche : un WAIT ne peut pas bloquer le CPU. On
 * implémente une attente coopérative : si la valeur ne correspond pas,
 * on rend la main immédiatement avec -EAGAIN (musl gère ce cas en
 * réessayant). Le WAKE réveille les attentes enregistrées.
 * ------------------------------------------------------------ */

const FUTEX_WAIT: u32 = 0;
const FUTEX_WAKE: u32 = 1;
const FUTEX_WAIT_BITSET: u32 = 9;
const FUTEX_WAKE_BITSET: u32 = 10;

const FUTEX_PRIVATE_FLAG: u32 = 128;
const FUTEX_CLOCK_REALTIME: u32 = 256;

/// Nombre maximal d'attentes futex enregistrées.
const FUTEX_MAX_WAITERS: usize = 16;

/// Une attente futex enregistrée.
#[derive(Clone, Copy)]
struct FutexWaiter {
    /// Adresse du mot de 32 bits surveillé.
    uaddr: u64,
    /// Valeur attendue.
    val: u32,
    /// Tâche (PID) en attente, 0 = slot libre.
    pid: u64,
}

static mut FUTEX_WAITERS: [FutexWaiter; FUTEX_MAX_WAITERS] = [
    FutexWaiter { uaddr: 0, val: 0, pid: 0 };
    FUTEX_MAX_WAITERS
];

/// sys_futex(uaddr, op, val, timeout, uaddr2, val3) — opérations futex.
fn sys_futex(uaddr: u64, op: u32, val: u32, _timeout: u64, _uaddr2: u64, val3: u32) -> i64 {
    if uaddr == 0 || uaddr % 4 != 0 {
        return -22; // -EINVAL
    }
    if !user_buf_ok(uaddr, 4) {
        return -14; // -EFAULT
    }

    // Les drapeaux privés/real-time sont acceptés mais sans effet.
    let op_base = op & !(FUTEX_PRIVATE_FLAG | FUTEX_CLOCK_REALTIME);

    match op_base {
        FUTEX_WAIT | FUTEX_WAIT_BITSET => {
            // Lire la valeur courante du mot.
            let cur = unsafe { core::ptr::read_volatile(uaddr as *const u32) };

            // Attendu : FUTEX_WAIT_BITSET compare sur 32 bits avec le
            // masque val3 ; FUTEX_WAIT compare l'égalité simple.
            let matches = if op_base == FUTEX_WAIT_BITSET {
                // BITSET : le masque sélectionne les bits à comparer.
                (cur ^ val) & val3 == 0
            } else {
                cur == val
            };

            if !matches {
                // La valeur a déjà changé : pas besoin d'attendre.
                return 0;
            }

            // Enregistrer l'attente (le noyau est mono-tâche : on ne
            // dort pas vraiment, on rend la main et musl réessaie).
            let pid = unsafe { CURRENT_PID };
            unsafe {
                for w in core::slice::from_raw_parts_mut(
                    core::ptr::addr_of_mut!(FUTEX_WAITERS).cast::<FutexWaiter>(),
                    FUTEX_MAX_WAITERS,
                ) {
                    if w.pid == 0 {
                        w.uaddr = uaddr;
                        w.val = val;
                        w.pid = pid;
                        break;
                    }
                }
            }
            // -EAGAIN : musl réessaie immédiatement (spin).
            -11
        }
        FUTEX_WAKE | FUTEX_WAKE_BITSET => {
            // Réveiller jusqu'à `val` attentes sur cette adresse.
            let mut woken = 0u32;
            unsafe {
                for w in core::slice::from_raw_parts_mut(
                    core::ptr::addr_of_mut!(FUTEX_WAITERS).cast::<FutexWaiter>(),
                    FUTEX_MAX_WAITERS,
                ) {
                    if w.pid != 0 && w.uaddr == uaddr && woken < val {
                        w.pid = 0;
                        w.uaddr = 0;
                        woken += 1;
                    }
                }
            }
            woken as i64
        }
        _ => -38, // -ENOSYS : opération non implémentée
    }
}

/* ------------------------------------------------------------
 * ioctl — contrôle des descripteurs (J4-B)
 *
 * Seuls les ioctl TTY sont implémentés à ce stade :
 *   TCGETS (0x5401)  : lit les attributs du terminal (termios)
 *   TCSETS (0x5402)  : écrit les attributs
 *   TIOCGWINSZ (0x5413) : lit la taille de la fenêtre (winsize)
 * ------------------------------------------------------------ */

const TCGETS: u64 = 0x5401;
const TCSETS: u64 = 0x5402;
const TIOCGWINSZ: u64 = 0x5413;

/// `struct termios` Linux x86-64 (60 octets).
#[repr(C)]
pub struct Termios {
    pub c_iflag: u32,
    pub c_oflag: u32,
    pub c_cflag: u32,
    pub c_lflag: u32,
    pub c_line: u8,
    pub c_cc: [u8; 19],
    pub c_ispeed: u32,
    pub c_ospeed: u32,
}

/// `struct winsize` (8 octets).
#[repr(C)]
pub struct Winsize {
    pub ws_row: u16,
    pub ws_col: u16,
    pub ws_xpixel: u16,
    pub ws_ypixel: u16,
}

/// Valeurs termios par défaut (équivalent `stty sane` simplifié).
const DEFAULT_TERMIOS: Termios = Termios {
    c_iflag: 0x0000_250B, // IGNBRK|BRKINT|ISTRIP|ICRNL|IXON
    c_oflag: 0x0000_0005, // OPOST|ONLCR
    c_cflag: 0x0000_00BF, // CS8|CREAD
    c_lflag: 0x0000_850B, // ISIG|ICANON|ECHO|ECHOE|ECHOK|IEXTEN
    c_line: 0,
    c_cc: [
        0x03, 0x1C, 0x7F, 0x15, 0x04, 0x00, 0x01, 0xFF,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00,
    ],
    c_ispeed: 0x0000_000F, // B38400
    c_ospeed: 0x0000_000F,
};

/// sys_ioctl(fd, request, arg) — contrôle d'un descripteur.
fn sys_ioctl(fd: u64, request: u64, arg: u64) -> i64 {
    if fd as usize >= MAX_FD {
        return -9; // -EBADF
    }

    match request {
        TCGETS => {
            if !user_buf_writable(arg, core::mem::size_of::<Termios>() as u64) {
                return -14; // -EFAULT
            }
            unsafe {
                core::ptr::write_volatile(arg as *mut Termios, DEFAULT_TERMIOS);
            }
            0
        }
        TCSETS => {
            // Accepté sans effet : le terminal est en mode canonique.
            0
        }
        TIOCGWINSZ => {
            if !user_buf_writable(arg, core::mem::size_of::<Winsize>() as u64) {
                return -14; // -EFAULT
            }
            // 80 × 24 : la console VGA.
            let ws = Winsize { ws_row: 24, ws_col: 80, ws_xpixel: 0, ws_ypixel: 0 };
            unsafe {
                core::ptr::write_volatile(arg as *mut Winsize, ws);
            }
            0
        }
        _ => -25, // -ENOTTY : ioctl inconnu
    }
}

/* ------------------------------------------------------------
 * signaux (J4-B)
 *
 * Seul SIGKILL (9) est traité : il termine le processus. Les autres
 * signaux sont acceptés mais sans effet (pas de livraison réelle).
 * ------------------------------------------------------------ */

const SIGKILL: u64 = 9;
const SIGTERM: u64 = 15;
const SIGINT: u64 = 2;

/// sys_rt_sigaction(signum, act, oldact) — installe un gestionnaire.
///
/// Version minimale : accepte l'appel et mémorise le gestionnaire pour
/// SIGCHLD. Pas de livraison réelle (le noyau ne lève pas de signaux).
fn sys_rt_sigaction(signum: u64, act: u64, oldact: u64) -> i64 {
    if signum == 0 || signum > 64 {
        return -22; // -EINVAL
    }
    if oldact != 0 && !user_buf_writable(oldact, 24) {
        return -14; // -EFAULT
    }
    if oldact != 0 {
        // Ancien gestionnaire : SIG_DFL (0).
        unsafe { core::ptr::write_bytes(oldact as *mut u8, 0, 24) };
    }
    if act != 0 && !user_buf_ok(act, 24) {
        return -14; // -EFAULT
    }
    let _ = signum;
    0
}

/// sys_rt_sigprocmask(how, set, oldset) — masque de signaux.
fn sys_rt_sigprocmask(_how: u64, set: u64, oldset: u64) -> i64 {
    if oldset != 0 {
        if !user_buf_writable(oldset, 8) {
            return -14; // -EFAULT
        }
        unsafe { core::ptr::write_volatile(oldset as *mut u64, 0) };
    }
    if set != 0 && !user_buf_ok(set, 8) {
        return -14; // -EFAULT
    }
    0
}

/// sys_kill(pid, sig) — envoie un signal à un processus.
fn sys_kill(pid: u64, sig: u64) -> i64 {
    if pid == 0 {
        return -22; // -EINVAL
    }
    // Seul SIGKILL est réellement traité : le processus visé devient
    // zombie s'il est connu.
    unsafe { crate::vfs::signalfd_notify(sig) };
    if sig == SIGKILL || sig == SIGTERM || sig == SIGINT {
        unsafe {
            for i in 0..MAX_PROCESSES {
                if let Some(proc) = PROCESSES[i] {
                    if proc.pid == pid && proc.state == ProcState::Running {
                        PROCESSES[i] = Some(Process {
                            state: ProcState::Zombie,
                            exit_code: 0,
                            ..proc
                        });
                        return 0;
                    }
                }
            }
        }
        return -3; // -ESRCH
    }
    // Les autres signaux (dont SIGCHLD) sont acceptés sans effet.
    0
}

/// sys_tgkill(tgid, tid, sig) — kill ciblé par thread.
fn sys_tgkill(tgid: u64, _tid: u64, sig: u64) -> i64 {
    sys_kill(tgid, sig)
}

/// sys_getrandom(buf, count, flags) — générateur aléatoire.
///
/// Remplit avec des octets dérivés du compteur de ticks et du PIT.
fn sys_getrandom(buf: u64, count: u64, _flags: u64) -> i64 {
    if !user_buf_writable(buf, count) {
        return -14; // -EFAULT
    }
    unsafe {
        let ticks = crate::irq::ticks();
        for i in 0..count as usize {
            let b = crate::io::inb(0x40);
            let mixed = b ^ ((ticks >> (i % 8)) as u8);
            core::ptr::write_volatile((buf as *mut u8).add(i), mixed);
        }
    }
    count as i64
}

/// sys_memfd_create(name, flags) — fichier anonyme en mémoire.
///
/// Version minimale : renvoie un descripteur factice (pas de fichier
/// réel). Accepté pour que musl ne échoue pas.
fn sys_memfd_create(name: u64, _flags: u64) -> i64 {
    if name != 0 && !user_buf_ok(name, 64) {
        return -14; // -EFAULT
    }
    // Ouvre un inode /dev/zero comme substitut.
    match unsafe { crate::vfs::lookup(b"zero") } {
        Some(inode) => unsafe {
            match crate::vfs::open(inode, None) {
                Some(fd) => fd as i64,
                None => -28, // -ENOSPC
            }
        },
        None => -2, // -ENOENT
    }
}

/// sys_exit(code) — termine le processus utilisateur ELF (J3.3).
///
/// Le handler fixe EXIT_REQUESTED (1) et RCX (-> pf_test) pour que
/// syscall_entry transfère le contrôle en R0 via jmp *%rcx (même
/// mécanisme que SYS_TEST_DONE, mais déclenché par sys_exit au lieu
/// de 0x1FF). RAX = 0 (valeur de retour inutilisée — sysret n'est
/// pas utilisé, le contrôle passe directement vers pf_test).
fn sys_exit(gpr_ptr: u64, code: u64) -> i64 {
    let my_pid = unsafe { CURRENT_PID };
    let my_task = unsafe { if USER_TASK_ID != 0 { USER_TASK_ID } else { task::CURRENT } };
    crate::console::print(format_args!(
        "\nJ3.3: processus ELF termine (exit code {})...\n",
        code
    ));

    // J4-C coopératif : si je suis un enfant fork et que mon parent est
    // suspendu (Waiting/Ready avec contexte), je deviens zombie et je
    // rends la main au parent via PENDING_SWITCH. Le handle_syscall
    // chargera son contexte ; son RAX (retour wait4) doit être mon pid :
    // on le pose dans son SavedCtx avant le switch.
    unsafe {
        // Marquer mon état zombie + exit_code dans PROCESSES.
        for i in 0..MAX_PROCESSES {
            if let Some(proc) = PROCESSES[i] {
                if proc.task_id == my_task {
                    PROCESSES[i] = Some(Process { state: ProcState::Zombie, exit_code: code as i64, ..proc });
                    let parent_task = proc.parent_task;
                    let parent_pid = proc.ppid;
                    TASK_STATE[my_task] = 3;
                    // Parent suspendu avec contexte ?
                    if CTXS[parent_task].is_some() && TASK_STATE[parent_task] != 3 {
                        // wstatus du parent (RSI sauvegardé à wait4) : code<<8.
                        if let Some(pctx) = &mut CTXS[parent_task] {
                            let wstatus = pctx.gprs[4]; // RSI offset 32 -> index 4
                            if wstatus != 0 && user_buf_writable(wstatus, 4) {
                                core::ptr::write_volatile(wstatus as *mut i32, (code as i32) << 8);
                            }
                            pctx.gprs[0] = my_pid; // RAX = pid enfant (retour wait4)
                            pctx.pid = parent_pid;
                        }
                        PENDING_SWITCH = parent_task;
                        // Le handle_syscall écrira RAX=0 (ret de sys_exit) dans
                        // le bloc courant, puis chargera le parent dont le RAX
                        // sauvegardé (my_pid) prend le dessus. On retourne
                        // my_pid pour rester cohérent si un jour le chemin change.
                        return my_pid as i64;
                    }
                    break;
                }
            }
        }
    }

    // Sinon (processus initial sans parent, ou parent non suspendu) :
    // comportement historique -> sortie vers pf_test en R0.
    unsafe {
        core::ptr::write_volatile(core::ptr::addr_of_mut!(EXIT_REQUESTED), 1u8);
        set_gpr(gpr_ptr, SYS_RCX, pf_test as *const () as u64);
        // W3 : RFLAGS utilisateur = 0 (IF=0) — le bit 1 (TF) n'est pas un
        // masque d'interruption.
        set_gpr(gpr_ptr, SYS_R11, 0x0);
    }
    0
}


/* ------------------------------------------------------------ *
 * J4-D : clone, epoll, eventfd, signalfd, timerfd
 * ------------------------------------------------------------ */

/// sys_clone(flags, stack, parent_tid, tls, child_tid)
/// `CLONE_THREAD` (0x10000) non supporté (-ENOSYS) ; le reste = fork.
fn sys_clone(gpr_ptr: u64, flags: u64, _stack: u64, _ptid: u64, _tls: u64, _ctid: u64) -> i64 {
    if flags & 0x0001_0000 != 0 {
        return -38; // -ENOSYS : threads non supportés à ce stade
    }
    sys_fork(gpr_ptr)
}

fn sys_epoll_create1(_flags: u64) -> i64 {
    match unsafe { crate::vfs::epoll_create() } {
        Some(fd) => fd as i64,
        None => -24, // -EMFILE
    }
}

fn sys_epoll_ctl(epfd: u64, op: u64, fd: u64, event_ptr: u64) -> i64 {
    if event_ptr == 0 && op != 2 {
        return -14;
    }
    if event_ptr != 0 && !user_buf_ok(event_ptr, 12) { return -14; }
    let (events, data) = if event_ptr != 0 {
        unsafe {
            let ev = core::ptr::read_unaligned(event_ptr as *const u32);
            let d = core::ptr::read_unaligned((event_ptr + 4) as *const u64);
            (ev, d)
        }
    } else { (0, 0) };
    unsafe { crate::vfs::epoll_ctl(epfd as usize, op as u32, fd as usize, events, data) }
}

fn sys_epoll_wait(epfd: u64, events_ptr: u64, maxevents: u64, _timeout: i64) -> i64 {
    if events_ptr == 0 || maxevents == 0 || maxevents > 1024 {
        return -22;
    }
    let capacity = core::cmp::min(maxevents, 32) * 12;
    if !user_buf_writable(events_ptr, capacity) { return -14; }
    // Copie locale (12 o max par événement, 32 max ici) puis vers user.
    let mut tmp = [0u8; 12 * 32];
    let n = unsafe { crate::vfs::epoll_wait(epfd as usize, tmp.as_mut_ptr(), core::cmp::min(maxevents as usize, 32)) };
    if n > 0 {
        unsafe { core::ptr::copy_nonoverlapping(tmp.as_ptr(), events_ptr as *mut u8, n * 12) };
    }
    n as i64
}

fn sys_eventfd(init: u64, _flags: u64) -> i64 {
    match unsafe { crate::vfs::eventfd_create() } {
        Some(fd) => {
            if init != 0 {
                let buf = [0u8; 8];
                let _ = unsafe { crate::vfs::write(fd, buf.as_ptr(), 8) };
                let b = init.to_ne_bytes();
                let _ = unsafe { crate::vfs::write(fd, b.as_ptr(), 8) };
            }
            fd as i64
        }
        None => -24,
    }
}

fn sys_signalfd(fd: u64, mask_ptr: u64, _sigsetsize: u64) -> i64 {
    if fd != u64::MAX && mask_ptr == 0 {
        return -22;
    }
    // mask_ptr pointe sur 8 octets (sigset_t minimal) ; fd==-1 = création.
    if fd == u64::MAX {
        if mask_ptr != 0 && !user_buf_ok(mask_ptr, 8) { return -14; }
        let mask = if mask_ptr != 0 { unsafe { core::ptr::read_unaligned(mask_ptr as *const u64) } } else { 0 };
        match unsafe { crate::vfs::signalfd_create(mask) } {
            Some(nfd) => nfd as i64,
            None => -24,
        }
    } else {
        // fd fourni : on ne supporte pas la mise à jour de masque.
        -22
    }
}

fn sys_timerfd_create(_clockid: u64, _flags: u64) -> i64 {
    match unsafe { crate::vfs::timerfd_create() } {
        Some(fd) => fd as i64,
        None => -24,
    }
}

fn sys_timerfd_settime(fd: u64, _flags: u64, new_value: u64, _old_value: u64) -> i64 {
    if new_value == 0 { return -14; }
    if !user_buf_ok(new_value, 32) { return -14; }
    unsafe {
        let v_sec = core::ptr::read_unaligned(new_value as *const u64);
        let v_nsec = core::ptr::read_unaligned((new_value + 8) as *const u64);
        let i_sec = core::ptr::read_unaligned((new_value + 16) as *const u64);
        let i_nsec = core::ptr::read_unaligned((new_value + 24) as *const u64);
        let vt = v_sec * 100 + (v_nsec + 10_000_000) / 10_000_000;
        let it = i_sec * 100 + (i_nsec + 10_000_000) / 10_000_000;
        crate::vfs::timerfd_settime(fd as usize, vt, it);
    }
    0
}


/* ------------------------------------------------------------ *
 * J5-B : sockets UDP minimaux (AF_INET/SOCK_DGRAM)
 * ------------------------------------------------------------ */

fn cksum(data: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    let mut i = 0;
    while i + 1 < data.len() { sum = sum.wrapping_add(((data[i] as u32) << 8) | data[i+1] as u32); i += 2; }
    if i < data.len() { sum = sum.wrapping_add((data[i] as u32) << 8); }
    while sum >> 16 != 0 { sum = (sum & 0xFFFF) + (sum >> 16); }
    !(sum as u16)
}

unsafe fn parse_sockaddr(ptr: u64) -> Option<([u8; 4], u16)> {
    if ptr == 0 || !user_buf_ok(ptr, 16) { return None; }
    let fam = core::ptr::read_unaligned(ptr as *const u16);
    if fam != 2 { return None; }
    let port_be = core::ptr::read_unaligned((ptr + 2) as *const u16);
    let ip = [
        core::ptr::read_volatile((ptr + 4) as *const u8),
        core::ptr::read_volatile((ptr + 5) as *const u8),
        core::ptr::read_volatile((ptr + 6) as *const u8),
        core::ptr::read_volatile((ptr + 7) as *const u8),
    ];
    Some((ip, u16::from_be(port_be)))
}

fn sys_socket(domain: u64, sock_type: u64, _protocol: u64) -> i64 {
    if domain != 2 { return -93; }
    if sock_type != 2 { return -93; }
    match unsafe { crate::vfs::socket_create() } {
        Some(fd) => fd as i64,
        None => -24,
    }
}

fn sys_bind(fd: u64, addr: u64, _len: u64) -> i64 {
    match unsafe { parse_sockaddr(addr) } {
        Some((_ip, port)) => if unsafe { crate::vfs::socket_bind(fd as usize, port) } { 0 } else { -9 },
        None => -22,
    }
}

fn sys_connect(fd: u64, addr: u64, _len: u64) -> i64 {
    match unsafe { parse_sockaddr(addr) } {
        Some((ip, port)) => if unsafe { crate::vfs::socket_connect(fd as usize, ip, port) } { 0 } else { -9 },
        None => -22,
    }
}

fn sys_listen(_fd: u64, _backlog: u64) -> i64 { 0 }
fn sys_setsockopt(_fd: u64, _level: u64, _name: u64, _optval: u64, _optlen: u64) -> i64 { 0 }
fn sys_getsockopt(_fd: u64, _level: u64, _name: u64, _optval: u64, _optlen: u64) -> i64 { -95 }

fn sys_sendto(fd: u64, buf: u64, len: u64, _flags: u64, dest: u64, _destlen: u64) -> i64 {
    if !unsafe { crate::vfs::socket_fd_ok(fd as usize) } { return -9; }
    if buf == 0 || !user_buf_writable(buf, len) { return -14; }
    let (dst_ip, dst_port) = if dest != 0 {
        match unsafe { parse_sockaddr(dest) } { Some(v) => v, None => return -22 }
    } else {
        match unsafe { crate::vfs::socket_peer(fd as usize) } { Some(v) => v, None => return -107 }
    };
    let src_port = unsafe { crate::vfs::socket_local_port(fd as usize) };
    let src_mac = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
    let src_ip = [10, 0, 2, 15];
    let dst_mac = match unsafe { crate::net::virtio_net::arp_resolve(dst_ip, 100) } {
        Some(m) => m,
        None => return -113,
    };
    let payload_len = len as usize;
    let udp_len = (8 + payload_len) as u16;
    let total_len = (20 + udp_len as usize) as u16;
    let frame_len = 14 + total_len as usize;
    if frame_len > 2048 { return -90; }
    let mut frame = [0u8; 2048];
    frame[0..6].copy_from_slice(&dst_mac);
    frame[6..12].copy_from_slice(&src_mac);
    frame[12..14].copy_from_slice(&[0x08, 0x00]);
    let o = 14;
    frame[o] = 0x45; frame[o+1] = 0;
    frame[o+2] = (total_len >> 8) as u8; frame[o+3] = (total_len & 0xFF) as u8;
    frame[o+4] = 0; frame[o+5] = 1;
    frame[o+8] = 64; frame[o+9] = 17;
    frame[o+12..o+16].copy_from_slice(&src_ip);
    frame[o+16..o+20].copy_from_slice(&dst_ip);
    let ck = cksum(&frame[o..o+20]);
    frame[o+10] = (ck >> 8) as u8; frame[o+11] = (ck & 0xFF) as u8;
    let u = o + 20;
    frame[u..u+2].copy_from_slice(&src_port.to_be_bytes());
    frame[u+2..u+4].copy_from_slice(&dst_port.to_be_bytes());
    frame[u+4..u+6].copy_from_slice(&udp_len.to_be_bytes());
    frame[u+6..u+8].copy_from_slice(&[0, 0]);
    unsafe { core::ptr::copy_nonoverlapping(buf as *const u8, frame.as_mut_ptr().add(u+8), payload_len) };
    let sent = unsafe { crate::net::virtio_net::send(&frame[..frame_len]) };
    if sent == 0 { return -101; }
    payload_len as i64
}

fn sys_recvfrom(fd: u64, buf: u64, len: u64, _flags: u64, src: u64, srclen: u64) -> i64 {
    if !unsafe { crate::vfs::socket_fd_ok(fd as usize) } { return -9; }
    if buf == 0 || !user_buf_writable(buf, len) { return -14; }
    if src != 0 && srclen >= 16 && !user_buf_writable(src, 16) { return -14; }
    let my_port = unsafe { crate::vfs::socket_local_port(fd as usize) };
    let mut rbuf = [0u8; 2048];
    for _ in 0..200 {
        let got = unsafe { crate::net::virtio_net::recv(&mut rbuf) };
        if got >= 42 && rbuf[12..14] == [0x08, 0x00] && rbuf[14] >> 4 == 4 && rbuf[14 + 9] == 17 {
            let ihl = (rbuf[14] & 0x0F) as usize * 4;
            let u = 14 + ihl;
            if u + 8 <= got && got >= u + 8 {
                let dport = u16::from_be_bytes([rbuf[u+2], rbuf[u+3]]);
                if dport == my_port {
                    let sport = u16::from_be_bytes([rbuf[u], rbuf[u+1]]);
                    let payload = &rbuf[u+8..got];
                    unsafe { crate::vfs::socket_queue(fd as usize, [rbuf[14+12], rbuf[14+13], rbuf[14+14], rbuf[14+15]], sport, payload) };
                    break;
                }
            }
        }
    }
    let n = unsafe { crate::vfs::socket_take(fd as usize, buf as *mut u8, len as usize) };
    if n == 0 { return -11; }
    if src != 0 && srclen >= 16 {
        unsafe {
            if let Some((ip, port, _)) = crate::vfs::socket_rx_info(fd as usize) {
                core::ptr::write_unaligned(src as *mut u16, 2u16);
                core::ptr::write_unaligned((src + 2) as *mut u16, port.to_be());
                core::ptr::copy_nonoverlapping(ip.as_ptr(), (src + 4) as *mut u8, 4);
                core::ptr::write_bytes((src + 8) as *mut u8, 0, 8);
            }
        }
    }
    n as i64
}

/// sys_getpid() — retourne le PID courant.
fn sys_getpid() -> i64 {
    unsafe { core::ptr::read_volatile(core::ptr::addr_of!(CURRENT_PID)) as i64 }
}

/// sys_getcwd() — retourne le répertoire courant.
pub fn sys_getcwd(buf: u64, size: u64) -> i64 {
    if !user_buf_writable(buf, size) {
        return -14; // -EFAULT : buffer user invalide
    }
    unsafe {
        let cwd = core::ptr::addr_of!(CURRENT_CWD) as *const u8;
        let len = core::ptr::read_volatile(core::ptr::addr_of!(CURRENT_CWD))
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(0);
        let copy_len = core::cmp::min(len as u64, size);
        core::ptr::copy_nonoverlapping(cwd, buf as *mut u8, copy_len as usize);
        // écrire le NUL terminal si pas déjà présent
        if copy_len < size {
            *((buf + copy_len) as *mut u8) = 0;
        }
        (copy_len + 1) as i64
    }
}

/// sys_chdir() — change le répertoire courant.
pub fn sys_chdir(path: u64) -> i64 {
    if !user_buf_ok(path, 64) {
        return -14; // -EFAULT : chemin user invalide
    }
    unsafe {
        let mut buf = [0u8; 64];
        for i in 0..63 {
            let byte = core::ptr::read_volatile((path + i as u64) as *const u8);
            if byte == 0 { break; }
            buf[i] = byte;
        }
        let len = buf.iter().position(|&b| b == 0).unwrap_or(0);
        if len == 0 || len >= 64 { return -34; }  // -ENAMETOOLONG
        let cwd = core::ptr::addr_of_mut!(CURRENT_CWD) as *mut u8;
        core::ptr::copy_nonoverlapping(buf.as_ptr(), cwd, len + 1);
    }
    0
}

/// sys_dup() — duplique un descripteur de fichier vers le premier fd
/// libre >= 3 (implémentation via le VFS — CR-1/CR-4).
pub fn sys_dup(oldfd: u64) -> i64 {
    match unsafe { crate::vfs::dup(oldfd as usize) } {
        Ok(fd) => fd as i64,
        Err(e) => e,
    }
}

/// sys_dup2() — duplique oldfd vers newfd.
/// Ferme `newfd` s'il était ouvert (implémentation via le VFS — CR-1/CR-4).
pub fn sys_dup2(oldfd: u64, newfd: u64) -> i64 {
    match unsafe { crate::vfs::dup2(oldfd as usize, newfd as usize) } {
        Ok(_) => newfd as i64,
        Err(e) => e,
    }
}

/// sys_gettid() — retourne le TID courant (= PID en l'absence de threads).
fn sys_gettid() -> i64 {
    sys_getpid()
}

/// Lit une chaîne NUL-terminée depuis l'espace utilisateur.
/// `ptr` doit être validé (user_buf_ok) avant l'appel — CR-3/W4.
unsafe fn read_user_str(ptr: u64) -> Option<[u8; 64]> {
    if ptr == 0 { return None; }
    let mut buf = [0u8; 64];
    // Valider une fois par page : exiger 64 octets accessibles échoue
    // dès qu'une chaîne argv touche la fin d'une page.
    for i in 0..63 {
        if i == 0 || (ptr + i as u64) & 0xFFF == 0 {
            if !user_buf_ok(ptr + i as u64, 1) { return None; }
        }
        let byte = core::ptr::read_volatile((ptr + i as u64) as *const u8);
        if byte == 0 {
            break;
        }
        buf[i] = byte;
    }
    Some(buf)
}

/// sys_openat(dirfd, pathname, flags, mode) — ouvre un fichier.
///
/// Résout d'abord dans le VFS (fichiers /dev, /proc, répertoires), puis
/// dans l'initrd. Retourne le descripteur, ou -errno.
fn sys_openat(_dirfd: i64, pathname: u64, _flags: u64, _mode: u64) -> i64 {
    let name = match unsafe { read_user_str(pathname) } {
        Some(name) => name,
        None => return -14,
    };
    let len = name.iter().position(|&b| b == 0).unwrap_or(64);
    let name_slice = &name[..len];

    // 1. VFS : /dev, /proc, répertoires.
    if let Some(inode) = unsafe { crate::vfs::lookup(name_slice) } {
        return unsafe {
            match crate::vfs::open(inode, None) {
                Some(fd) => fd as i64,
                None => -28, // -ENOSPC
            }
        };
    }

    // 2. Initrd : fichiers réguliers.
    match crate::initrd::find(name_slice) {
        Some((data, size)) => {
            let inode = crate::vfs::Inode {
                file_type: crate::vfs::FileType::Regular,
                minor: 0,
                data: data as *const u8,
                size,
            };
            unsafe {
                if let Some(fd) = crate::vfs::open(inode, None) {
                    fd as i64
                } else {
                    -28 // -ENOSPC
                }
            }
        }
        None => -2, // -ENOENT
    }
}

/// sys_newfstatat(dirfd, pathname, statbuf, flags) — stat via le VFS.
fn sys_newfstatat(_dirfd: i64, pathname: u64, statbuf: u64, _flags: u64) -> i64 {
    let name = match unsafe { read_user_str(pathname) } {
        Some(name) => name,
        None => return -14,
    };
    let len = name.iter().position(|&b| b == 0).unwrap_or(64);
    let name_slice = &name[..len];

    match unsafe { crate::vfs::lookup(name_slice) } {
        Some(inode) => {
            // CR-3 : le buffer stat user est valide avant écriture noyau.
    if !user_buf_writable(statbuf, 144) {
                return -14; // -EFAULT
            }
            unsafe {
                core::ptr::write_bytes(statbuf as *mut u8, 0, 144);
                let mode = match inode.file_type {
                    crate::vfs::FileType::Regular => 0x81A4,   // S_IFREG | 0644
                    crate::vfs::FileType::Ext2File => 0x81A4,  // ext2 regular file
                    crate::vfs::FileType::CharDev => 0x21A4,   // S_IFCHR | 0644
                    crate::vfs::FileType::Directory | crate::vfs::FileType::Ext2Directory => 0x41ED, // S_IFDIR | 0755
                    crate::vfs::FileType::Pipe => 0x81A4,      // S_IFIFO | 0644
                    crate::vfs::FileType::ProcFile => 0x81A4,  // S_IFIFO | 0644
                    _ => 0x81A4,
                };
                // struct stat x86_64 : dev@0 ino@8 nlink@16 mode@24
                // uid@32 gid@36 rdev@40 size@48. Les offsets
                // historiques (mode@16, size@40) écrasaient nlink et
                // gid : BusyBox `ls` lisait un mode nul et abortait.
                core::ptr::write_volatile((statbuf + 16) as *mut u64, 1);
                core::ptr::write_volatile((statbuf + 24) as *mut u32, mode);
                core::ptr::write_volatile((statbuf + 48) as *mut u64, inode.size as u64);
            }
            0
        }
        None => -2, // -ENOENT
    }
}

/* ------------------------------------------------------------
 * Handler principal — appelé par syscall_entry (isr.s)
 * ------------------------------------------------------------ */

/// Point d'entrée du handler syscall.
///
/// `gpr_ptr` pointe vers le bloc GPR de 15 registres (120 octets)
/// sauvegardé par `syscall_entry`. Le handler :
///   1. Lit le numéro de syscall (RAX à offset 0)
///   2. Lit les arguments (RDI/RSI/RDX/R10/R8/R9)
///   3. Appelle le syscall correspondant
///   4. Écrit la valeur de retour dans RAX (offset 0)
///
/// Pour `exit`/`exit_group` (J3.3), le handler fixe EXIT_REQUESTED + RCX
/// (-> pf_test) pour un retour en R0 via jmp *%rcx. RAX = 0 (inutilisé).
/// Pour `SYS_TEST_DONE` (J3.2), le handler modifie RCX (-> ring0_after_test) et
/// fixe le drapeau SYSCALL_TEST_DONE pour un retour en anneau 0 via
/// `jmp *%rcx` (iretq non utilisable sous QEMU TCG 8.2 : CS chargé de
/// STAR[47:32] = KERNEL_DS 0x10 au lieu de STAR[63:48] = KERNEL_CS 0x38).
/// Pour les autres, `sysret` restaure RCX (user RIP) et R11 (user RFLAGS),
/// puis retourne en anneau 3.
#[no_mangle]
pub extern "C" fn handle_syscall(gpr_ptr: u64) {
    unsafe { VTICKS += 1; }
    let nr = unsafe { gpr(gpr_ptr, SYS_RAX) } as u64;
    let arg1 = unsafe { gpr(gpr_ptr, SYS_RDI) } as u64;
    let arg2 = unsafe { gpr(gpr_ptr, SYS_RSI) } as u64;
    let arg3 = unsafe { gpr(gpr_ptr, SYS_RDX) } as u64;
    let arg4 = unsafe { gpr(gpr_ptr, SYS_R10) };
    let arg5 = unsafe { gpr(gpr_ptr, SYS_R8) };
    // W6 : l'offset de mmap est le 6e argument (registre R9 pour la
    // convention syscall), pas le 5e (R8).
    let arg6 = unsafe { gpr(gpr_ptr, SYS_R9) };


    // J4-C : sauvegarder le contexte du processus dans sa tâche, pour
    // que `fork` puisse le cloner. Seulement si un processus userland
    // est enregistré (USER_TASK_ID != 0).
    unsafe {
        let user_task = if task::CURRENT < task::MAX_TASKS && task::TASKS[task::CURRENT].is_user {
            task::CURRENT
        } else {
            USER_TASK_ID
        };
        if user_task != 0 {
            save_user_context(user_task, gpr_ptr);
        }
    }

    let ret: i64 = match nr {
        SYS_READ => sys_read(arg1, arg2, arg3),
        SYS_SENDFILE => sys_sendfile(arg1, arg2, arg3, arg4),
        SYS_WRITEV => sys_writev(arg1, arg2, arg3),
        SYS_WRITE => sys_write(arg1, arg2, arg3),
        // Linux conserve `open` (2) sur x86-64 ; musl static l'utilise pour
        // cat. Les deux appels partagent la même résolution VFS/initrd.
        SYS_OPEN => sys_openat(-100, arg1, arg2, arg3),
        SYS_OPENAT => sys_openat(arg1 as i64, arg2, arg3, arg4),
        SYS_CLOSE => sys_close(arg1),
        SYS_BRK => sys_brk(arg1),
        SYS_GETPID => sys_getpid(),
        // Identité minimale et appels inertes attendus par musl/BusyBox.
        SYS_GETUID | SYS_GETEUID => 0,
        SYS_GETPPID => 1,
        SYS_GETGID | SYS_GETEGID => 0,
        SYS_READLINKAT => 0,
        SYS_PRLIMIT64 => 0,
        SYS_RSEQ => -38,
        SYS_TIME => crate::irq::ticks() as i64 / 100,
        SYS_GETTID => sys_gettid(),
        SYS_MMAP => sys_mmap(arg1, arg2, arg3, arg4, arg5 as i64, arg6),
        SYS_NEWFSTATAT => sys_newfstatat(arg1 as i64, arg2, arg3, arg4),
        SYS_FORK => sys_fork(gpr_ptr),
        SYS_CLONE => sys_clone(gpr_ptr, arg1, arg2, arg3, arg4, arg5),
        SYS_EPOLL_CREATE1 => sys_epoll_create1(arg1),
        SYS_EPOLL_CTL => sys_epoll_ctl(arg1, arg2, arg3, arg4),
        SYS_EPOLL_WAIT => sys_epoll_wait(arg1, arg2, arg3, arg4 as i64),
        SYS_EPOLL_PWAIT => sys_epoll_wait(arg1, arg2, arg3, arg4 as i64),
        SYS_EVENTFD => sys_eventfd(arg1, arg2),
        SYS_EVENTFD2 => sys_eventfd(arg1, arg2),
        SYS_SIGNALFD => sys_signalfd(arg1, arg2, arg3),
        SYS_SIGNALFD4 => sys_signalfd(arg1, arg2, arg3),
        SYS_TIMERFD_CREATE => sys_timerfd_create(arg1, arg2),
        SYS_TIMERFD_SETTIME => sys_timerfd_settime(arg1, arg2, arg3, arg4),
        SYS_TIMERFD_GETTIME => {
            if arg2 == 0 || !user_buf_writable(arg2, 32) { -14 }
            else { unsafe { core::ptr::write_bytes(arg2 as *mut u8, 0, 32) }; 0 }
        },
        SYS_SOCKET => sys_socket(arg1, arg2, arg3),
        SYS_BIND => sys_bind(arg1, arg2, arg3),
        SYS_CONNECT => sys_connect(arg1, arg2, arg3),
        SYS_LISTEN => sys_listen(arg1, arg2),
        SYS_SETSOCKOPT => sys_setsockopt(arg1, arg2, arg3, arg4, arg5),
        SYS_GETSOCKOPT => sys_getsockopt(arg1, arg2, arg3, arg4, arg5),
        SYS_SENDTO => sys_sendto(arg1, arg2, arg3, arg4, arg5, arg6),
        SYS_RECVFROM => sys_recvfrom(arg1, arg2, arg3, arg4, arg5, arg6),
        SYS_SENDMSG | SYS_RECVMSG => -38, // -ENOSYS : msghdr/iovec non implémenté
        SYS_SOCKETPAIR => -93,
        SYS_ACCEPT => -95,
        SYS_ACCEPT4 => -95,
        SYS_EXECVE => sys_execve(arg1, arg2, arg3),
        SYS_WAIT4 => sys_wait4(arg1 as i64, arg2, arg3),
        SYS_GETCWD => sys_getcwd(arg1 as u64, arg2 as u64),
        SYS_CHDIR => sys_chdir(arg1 as u64),
        SYS_DUP => sys_dup(arg1 as u64),
        SYS_DUP2 => sys_dup2(arg1 as u64, arg2 as u64),
        SYS_PIPE => sys_pipe(arg1),
        SYS_LSEEK => sys_lseek(arg1, arg2 as i64, arg3 as u32),
        SYS_MPROTECT => sys_mprotect(arg1, arg2, arg3),
        SYS_MUNMAP => sys_munmap(arg1, arg2),
        SYS_UNAME => sys_uname(arg1),
        SYS_GETDENTS64 => sys_getdents64(arg1, arg2, arg3),
        SYS_ARCH_PRCTL => sys_arch_prctl(arg1, arg2),
        SYS_PRCTL => sys_prctl(arg1, arg2, arg3, arg4, arg5),
        SYS_SET_TID_ADDRESS => sys_set_tid_address(arg1),
        SYS_SET_ROBUST_LIST => sys_set_robust_list(arg1, arg2),
        SYS_GET_ROBUST_LIST => sys_get_robust_list(arg1 as i64, arg2, arg3),
        SYS_FUTEX => sys_futex(arg1, arg2 as u32, arg3 as u32, arg4, arg5, arg6 as u32),
        SYS_IOCTL => sys_ioctl(arg1, arg2, arg3),
        SYS_RT_SIGACTION => sys_rt_sigaction(arg1, arg2, arg3),
        SYS_RT_SIGPROCMASK => sys_rt_sigprocmask(arg1, arg2, arg3),
        SYS_KILL => sys_kill(arg1, arg2),
        SYS_TGKILL => sys_tgkill(arg1, arg2, arg3),
        SYS_GETRANDOM => sys_getrandom(arg1, arg2, arg3),
        SYS_MEMFD_CREATE => sys_memfd_create(arg1, arg2),
        // fsync/fdatasync/sync : nos écritures disque sont synchrones
        // (IDE/AHCI sans cache d'écriture côté noyau) -> durability
        // inhérente, retour 0.
        SYS_FSYNC => 0,
        SYS_FDATASYNC => 0,
        SYS_SYNC => 0,
        SYS_EXIT | SYS_EXIT_GROUP => {
            sys_exit(gpr_ptr, arg1)
        }
        SYS_TEST_DONE => {
            // Le handler imprime le marqueur J3.2, modifie RCX (-> ring0_after_test)
            // et R11 (-> RFLAGS), puis fixe le drapeau SYSCALL_TEST_DONE.
            // syscall_entry utilise iretq au lieu de sysret pour revenir en R0.
            crate::console::print(format_args!(
                "J3.2: syscall/sysret + MSRs (LSTAR/STAR/SFMASK/EFER) + GDT R0/R3 - OK\n"
            ));
            unsafe {
                core::ptr::write_volatile(core::ptr::addr_of_mut!(SYSCALL_TEST_DONE), 1u8);
                set_gpr(gpr_ptr, SYS_RCX, ring0_after_test as *const () as u64);
                // W3 : RFLAGS utilisateur = 0 (IF=0).
                set_gpr(gpr_ptr, SYS_R11, 0x0);
            }
            0
        }
        _ => -38, // -ENOSYS
    };
    // Écrire la valeur de retour dans le slot RAX.
    unsafe { set_gpr(gpr_ptr, SYS_RAX, ret as u64) };



    // J4-C coopératif : appliquer un switch demandé (wait4 -> enfant,
    // exit -> parent) ou un round-robin générique vers un Ready.
    // On charge le contexte cible APRÈS l'écriture de RAX pour préserver
    // le RAX sauvegardé de la cible ; le processus courant est sauvé
    // avec son RAX de retour déjà posé.
    unsafe {
        let cur_task = if USER_TASK_ID != 0 { USER_TASK_ID } else { task::CURRENT };
        let target: Option<usize> = if PENDING_SWITCH != usize::MAX {
            let t = PENDING_SWITCH;
            PENDING_SWITCH = usize::MAX;
            Some(t)
        } else if !matches!(nr, SYS_FORK | SYS_WAIT4 | SYS_EXIT | SYS_EXIT_GROUP | SYS_EXECVE | SYS_TEST_DONE) {
            find_ready(cur_task)
        } else {
            None
        };
        if let Some(next) = target {
            // Sauver le courant (sauf si exit : il devient zombie, cf. sys_exit
            // qui a déjà marqué l'état ; on ne sauve pas un zombie).
            let cur_is_zombie = TASK_STATE[cur_task] == 3;
            if !cur_is_zombie {
                save_ctx(cur_task, CURRENT_PID, gpr_ptr);
                if nr == SYS_WAIT4 {
                    TASK_STATE[cur_task] = 2; // Waiting
                } else if TASK_STATE[cur_task] == 0 {
                    TASK_STATE[cur_task] = 1; // Ready (round-robin)
                }
            }
            if let Some(pid) = load_ctx(next, gpr_ptr) {
                CURRENT_PID = pid;
                USER_TASK_ID = next;
                TASK_STATE[next] = 0; // Running
            }
        }
    }
}
