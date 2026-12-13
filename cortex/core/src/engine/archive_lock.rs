use std::fs::File;
use std::io;

pub(super) struct Lock(File);

impl Lock {
	pub fn new(file: &File, exclusive: bool) -> io::Result<Self> {
		let handle = file.try_clone()?;
		platform::lock(&handle, exclusive)?;
		Ok(Self(handle))
	}
}

impl Drop for Lock {
	fn drop(&mut self) {
		platform::unlock(&self.0);
	}
}

#[cfg(not(windows))]
mod platform {
	use super::*;
	use fs2::FileExt;

	pub fn lock(file: &File, exclusive: bool) -> io::Result<()> {
		if exclusive {
			FileExt::lock_exclusive(file)
		} else {
			FileExt::lock_shared(file)
		}
	}

	pub fn unlock(file: &File) {
		let _ = FileExt::unlock(file);
	}
}

#[cfg(windows)]
mod platform {
	use super::*;
	use std::os::windows::io::AsRawHandle;
	use windows_sys::Win32::Storage::FileSystem::{
		LOCKFILE_EXCLUSIVE_LOCK, LockFileEx, UnlockFile,
	};
	use windows_sys::Win32::System::IO::OVERLAPPED;

	const LOCK_OFFSET_HIGH: u32 = 1 << 30;

	pub fn lock(file: &File, exclusive: bool) -> io::Result<()> {
		let mut range = OVERLAPPED::default();
		range.Anonymous.Anonymous.OffsetHigh = LOCK_OFFSET_HIGH;
		let flags = if exclusive {
			LOCKFILE_EXCLUSIVE_LOCK
		} else {
			0
		};
		if unsafe { LockFileEx(file.as_raw_handle(), flags, 0, 1, 0, &mut range) } == 0 {
			return Err(io::Error::last_os_error());
		}
		Ok(())
	}

	pub fn unlock(file: &File) {
		unsafe { UnlockFile(file.as_raw_handle(), 0, LOCK_OFFSET_HIGH, 1, 0) };
	}
}
