use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

static STOPPED: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
pub(super) fn install() {
	use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler};
	unsafe extern "system" fn handler(code: u32) -> i32 {
		if matches!(code, CTRL_C_EVENT | CTRL_BREAK_EVENT) {
			STOPPED.store(true, Ordering::Relaxed);
			return 1;
		}
		0
	}
	unsafe {
		SetConsoleCtrlHandler(Some(handler), 1);
	}
}

#[cfg(unix)]
pub(super) fn install() {
	extern "C" fn handler(_: libc::c_int) {
		STOPPED.store(true, Ordering::Relaxed);
	}
	unsafe {
		libc::signal(libc::SIGINT, handler as *const () as libc::sighandler_t);
	}
}

#[cfg(not(any(unix, windows)))]
pub(super) fn install() {}

pub(super) fn reset() {
	STOPPED.store(false, Ordering::Relaxed);
}

pub(super) fn check(deadline: Option<Instant>) -> Result<()> {
	if STOPPED.load(Ordering::Relaxed) {
		return Err(error("CANCELLED", "Request interrupted"));
	}
	if deadline.is_some_and(|end| Instant::now() >= end) {
		return Err(error("TIMEOUT", "Request deadline exceeded"));
	}
	Ok(())
}

pub(super) fn watch<T>(
	index: &TraceIndex,
	deadline: Option<Instant>,
	run: impl FnOnce() -> cortex_core::Result<T>,
) -> Result<T> {
	check(deadline)?;
	let result = std::thread::scope(|scope| {
		let (done, stopped) = mpsc::channel::<()>();
		scope.spawn(move || {
			while let Err(mpsc::RecvTimeoutError::Timeout) = stopped.recv_timeout(Duration::from_millis(20)) {
				if check(deadline).is_err() {
					index.cancel();
					break;
				}
			}
		});
		let result = run();
		drop(done);
		result
	});
	index.reset_cancellation();
	check(deadline)?;
	Ok(result?)
}
