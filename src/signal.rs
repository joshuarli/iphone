//! One process-wide signal owner for every command that can block or write.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Mutex, MutexGuard};

use anyhow::{Result, bail, ensure};

static INTERRUPTED: AtomicBool = AtomicBool::new(false);
static SIGNAL: AtomicI32 = AtomicI32::new(0);
static INSTALL: Mutex<()> = Mutex::new(());

pub(crate) fn cancelled() -> bool {
    INTERRUPTED.load(Ordering::SeqCst)
}

extern "C" fn on_signal(signal: libc::c_int) {
    SIGNAL.store(signal, Ordering::SeqCst);
    if INTERRUPTED.swap(true, Ordering::SeqCst) {
        // SAFETY: restoring the default disposition and re-raising the same
        // signal uses only async-signal-safe libc calls.
        unsafe { libc::signal(signal, libc::SIG_DFL) };
        unsafe { libc::raise(signal) };
    }
}

pub(crate) struct SignalGuard {
    interrupt: libc::sighandler_t,
    terminate: libc::sighandler_t,
    _install: MutexGuard<'static, ()>,
}

impl SignalGuard {
    pub(crate) fn install() -> Result<Self> {
        let install = INSTALL.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        INTERRUPTED.store(false, Ordering::SeqCst);
        SIGNAL.store(0, Ordering::SeqCst);
        // SAFETY: on_signal only touches atomics and async-signal-safe libc calls.
        let interrupt = unsafe { libc::signal(libc::SIGINT, on_signal as *const () as libc::sighandler_t) };
        ensure!(interrupt != libc::SIG_ERR, "could not install the SIGINT handler");
        // SAFETY: same handler and preconditions as the SIGINT installation.
        let terminate = unsafe { libc::signal(libc::SIGTERM, on_signal as *const () as libc::sighandler_t) };
        if terminate == libc::SIG_ERR {
            // SAFETY: restoring the handler this guard installed.
            unsafe { libc::signal(libc::SIGINT, interrupt) };
            bail!("could not install the SIGTERM handler");
        }
        Ok(Self { interrupt, terminate, _install: install })
    }
}

impl Drop for SignalGuard {
    fn drop(&mut self) {
        if cancelled() {
            let signal = SIGNAL.load(Ordering::SeqCst);
            let signal = if signal == 0 { libc::SIGINT } else { signal };
            eprintln!(
                "Interrupted: stopping after the current operation; check the device before re-running."
            );
            // SAFETY: restoring the default disposition before re-raising lets
            // the process die by the signal, so the shell reports 130 or 143.
            unsafe { libc::signal(signal, libc::SIG_DFL) };
            unsafe { libc::raise(signal) };
            return;
        }
        // SAFETY: these handlers were installed by this guard and are restored.
        unsafe { libc::signal(libc::SIGINT, self.interrupt) };
        unsafe { libc::signal(libc::SIGTERM, self.terminate) };
    }
}
