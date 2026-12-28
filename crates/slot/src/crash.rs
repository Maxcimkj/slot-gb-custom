use std::ffi::{c_void, CStr};
use std::fmt::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "android")]
use std::sync::OnceLock;
use std::time::UNIX_EPOCH;

use slot_store::format_stamp;

const CRASH_MARK: &str = "slot: crash:";
const KEEP: usize = 5;
#[cfg(all(target_os = "android", target_arch = "aarch64"))]
const ANDROID_MCONTEXT: usize = 176;

static STOPPING: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "android")]
static BEFORE: OnceLock<[libc::sigaction; SIGNALS.len()]> = OnceLock::new();

const SIGNALS: [(i32, &str); 5] = [
    (libc::SIGSEGV, "SIGSEGV"),
    (libc::SIGBUS, "SIGBUS"),
    (libc::SIGILL, "SIGILL"),
    (libc::SIGFPE, "SIGFPE"),
    (libc::SIGABRT, "SIGABRT"),
];

pub fn keep_last_run(logs: &Path, offset: impl Fn(i64) -> i64) {
    let log = logs.join("slot.log");
    let Ok(text) = std::fs::read(&log) else {
        return;
    };
    let mark = CRASH_MARK.as_bytes();
    if text.windows(mark.len()).any(|w| w == mark) {
        let ended = std::fs::metadata(&log)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs() as i64);
        if let Err(e) = keep_report(&logs.join("crash"), ended + offset(ended), &text) {
            eprintln!("slot: crash log: {e}");
            return;
        }
    }
    let _ = std::fs::rename(&log, logs.join("slot.log.1"));
}

fn keep_report(dir: &Path, ended: i64, text: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(format!("slot-{}.log", format_stamp(ended))), text)?;
    let mut kept: Vec<_> = std::fs::read_dir(dir)?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("slot-") && n.ends_with(".log"))
        })
        .collect();
    kept.sort();
    for old in kept.iter().rev().skip(KEEP) {
        std::fs::remove_file(old)?;
    }
    Ok(())
}

pub fn install() {
    #[cfg(target_os = "android")]
    BEFORE.get_or_init(|| {
        SIGNALS.map(|(sig, _)| unsafe {
            let mut before: libc::sigaction = std::mem::zeroed();
            libc::sigaction(sig, std::ptr::null(), &mut before);
            before
        })
    });
    for (sig, _) in SIGNALS {
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = on_crash as *const () as usize;
            action.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK | libc::SA_RESETHAND;
            libc::sigemptyset(&mut action.sa_mask);
            libc::sigaction(sig, &action, std::ptr::null_mut());
        }
    }
    #[cfg(not(any(feature = "host", target_os = "android")))]
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_stop as *const () as usize;
        libc::sigemptyset(&mut action.sa_mask);
        libc::sigaction(libc::SIGTERM, &action, std::ptr::null_mut());
    }
}

#[cfg(not(any(feature = "host", target_os = "android")))]
extern "C" fn on_stop(_: i32) {
    STOPPING.store(true, Ordering::Relaxed);
}

pub fn stopping() -> bool {
    STOPPING.load(Ordering::Relaxed)
}

struct Line {
    buf: [u8; 1024],
    len: usize,
}

impl Write for Line {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let n = s.len().min(self.buf.len() - self.len);
        self.buf[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

extern "C" fn on_crash(sig: i32, info: *mut libc::siginfo_t, ctx: *mut c_void) {
    let mut line = Line {
        buf: [0; 1024],
        len: 0,
    };
    let name = SIGNALS
        .iter()
        .find(|(s, _)| *s == sig)
        .map_or("signal", |(_, n)| n);
    let addr = unsafe { fault_address(info) };
    let mut thread = [0 as libc::c_char; 32];
    #[cfg(not(target_os = "android"))]
    unsafe {
        libc::pthread_getname_np(libc::pthread_self(), thread.as_mut_ptr(), thread.len());
    }
    #[cfg(target_os = "android")]
    unsafe {
        libc::prctl(libc::PR_GET_NAME, thread.as_mut_ptr());
    }
    let thread = unsafe { CStr::from_ptr(thread.as_ptr()) }.to_string_lossy();
    let _ = write!(
        line,
        "{CRASH_MARK} {name} in thread {thread} addr {addr:#x} "
    );
    let (pc, lr) = unsafe { registers(ctx) };
    let _ = write!(line, "pc ");
    locate(&mut line, pc);
    if let Some(lr) = lr {
        let _ = write!(line, " lr ");
        locate(&mut line, lr);
    }
    let _ = writeln!(line);
    unsafe {
        libc::write(2, line.buf.as_ptr() as *const c_void, line.len);
        #[cfg(target_os = "android")]
        if hand_back(sig, info, ctx) {
            return;
        }
        libc::raise(sig);
    }
}

#[cfg(target_os = "android")]
unsafe fn hand_back(sig: i32, info: *mut libc::siginfo_t, ctx: *mut c_void) -> bool {
    let Some(at) = SIGNALS.iter().position(|(s, _)| *s == sig) else {
        return false;
    };
    let Some(before) = BEFORE.get().map(|all| &all[at]) else {
        return false;
    };
    libc::sigaction(sig, before, std::ptr::null_mut());
    if before.sa_flags & libc::SA_SIGINFO == 0 || before.sa_sigaction == libc::SIG_DFL {
        return false;
    }
    let handler: extern "C" fn(i32, *mut libc::siginfo_t, *mut c_void) =
        std::mem::transmute(before.sa_sigaction);
    handler(sig, info, ctx);
    true
}

fn locate(line: &mut Line, addr: usize) {
    let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
    if addr == 0 || unsafe { libc::dladdr(addr as *const c_void, &mut info) } == 0 {
        let _ = write!(line, "{addr:#x}");
        return;
    }
    let file = if info.dli_fname.is_null() {
        "?".into()
    } else {
        unsafe { CStr::from_ptr(info.dli_fname) }.to_string_lossy()
    };
    let _ = write!(
        line,
        "{addr:#x} {file}+{:#x}",
        addr.wrapping_sub(info.dli_fbase as usize)
    );
    if !info.dli_sname.is_null() {
        let sym = unsafe { CStr::from_ptr(info.dli_sname) }.to_string_lossy();
        let _ = write!(
            line,
            " ({sym}+{:#x})",
            addr.wrapping_sub(info.dli_saddr as usize)
        );
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
unsafe fn fault_address(info: *mut libc::siginfo_t) -> usize {
    (*info).si_addr() as usize
}

#[cfg(target_os = "macos")]
unsafe fn fault_address(info: *mut libc::siginfo_t) -> usize {
    (*info).si_addr as usize
}

#[cfg(all(target_os = "android", target_arch = "aarch64"))]
unsafe fn registers(ctx: *mut c_void) -> (usize, Option<usize>) {
    let mc = &*(ctx.byte_add(ANDROID_MCONTEXT) as *const libc::mcontext_t);
    (mc.pc as usize, Some(mc.regs[30] as usize))
}

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
unsafe fn registers(ctx: *mut c_void) -> (usize, Option<usize>) {
    let mc = &(*(ctx as *mut libc::ucontext_t)).uc_mcontext;
    (mc.pc as usize, Some(mc.regs[30] as usize))
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
unsafe fn registers(ctx: *mut c_void) -> (usize, Option<usize>) {
    let mc = &(*(ctx as *mut libc::ucontext_t)).uc_mcontext;
    (mc.gregs[libc::REG_RIP as usize] as usize, None)
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
unsafe fn registers(ctx: *mut c_void) -> (usize, Option<usize>) {
    let ss = &(*(*(ctx as *mut libc::ucontext_t)).uc_mcontext).__ss;
    (ss.__pc as usize, Some(ss.__lr as usize))
}

#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
unsafe fn registers(ctx: *mut c_void) -> (usize, Option<usize>) {
    let ss = &(*(*(ctx as *mut libc::ucontext_t)).uc_mcontext).__ss;
    (ss.__rip as usize, None)
}
