use super::prototype::{Kind, Prototype, proto};

pub(super) fn common(name: &str) -> Option<Prototype> {
	Some(match name {
		"creat" | "creat64" => proto!(Fd; path: CString, mode: Mode),
		"dup" => proto!(Fd; fd: Fd),
		"dup2" => proto!(Fd; fd: Fd, newFd: Int),
		"dup3" => proto!(Fd; fd: Fd, newFd: Int, flags: Raw),
		"close_range" => proto!(Int; first: UInt, last: UInt, flags: Raw),
		"read" | "write" => proto!(Long; fd: Fd, buf: Pointer, count: Size),
		"pread64" | "pwrite64" => proto!(Long; fd: Fd, buf: Pointer, count: Size, offset: Long),
		"readv" | "writev" => proto!(Long; fd: Fd, iov: Pointer, count: Int),
		"close" | "fsync" | "fdatasync" | "fchdir" => proto!(Int; fd: Fd),
		"lseek" => proto!(Long; fd: Fd, offset: Long, whence: Int),
		"mmap" | "mmap64" => {
			proto!(Pointer; addr: Pointer, length: Size, prot: Protection, flags: Raw, fd: Fd, offset: Long)
		}
		"mremap" => proto!(Pointer; addr: Pointer, oldSize: Size, newSize: Size, flags: Raw),
		"munmap" => proto!(Int; addr: Pointer, length: Size),
		"mprotect" => proto!(Int; addr: Pointer, length: Size, prot: Protection),
		"madvise" => proto!(Int; addr: Pointer, length: Size, advice: Int),
		"readlinkat" => proto!(Long; dirfd: DirFd, path: CString, buf: OutSizedStr, size: Size),
		"unlinkat" => proto!(Int; dirfd: DirFd, path: CString, flags: Raw),
		"mkdirat" => proto!(Int; dirfd: DirFd, path: CString, mode: Mode),
		"chdir" => proto!(Int; path: CString),
		"fstat" => proto!(Int; fd: Fd, stat: Pointer),
		"newfstatat" | "fstatat" => {
			proto!(Int; dirfd: DirFd, path: CString, stat: Pointer, flags: Raw)
		}
		"getpid" | "gettid" | "getppid" | "getuid" | "getgid" | "geteuid" | "getegid" => {
			proto!(UInt;)
		}
		"clock_gettime" | "clock_getres" => proto!(Int; clock: Int, timespec: Pointer),
		"gettimeofday" => proto!(Int; timeval: Pointer, timezone: Pointer),
		"uname" => proto!(Int; utsname: Pointer),
		"socket" => proto!(Fd; domain: Int, socketType: Int, protocol: Int),
		"connect" | "bind" => proto!(Int; fd: Fd, addr: Pointer, length: UInt),
		"getrandom" => proto!(Long; buf: Pointer, length: Size, flags: Raw),
		"kill" => proto!(Int; pid: Int, signal: Int),
		_ => return None,
	})
}

pub(super) fn syscall(name: &str) -> Option<Prototype> {
	Some(match name {
		"openat" => proto!(Fd; dirfd: DirFd, path: CString, flags: OpenFlags, mode: Mode),
		"openat2" => proto!(Fd; dirfd: DirFd, path: CString, how: Pointer, size: Size),
		"faccessat" => proto!(Int; dirfd: DirFd, path: CString, mode: Raw),
		"faccessat2" => proto!(Int; dirfd: DirFd, path: CString, mode: Raw, flags: Raw),
		"prctl" => proto!(Int; option: Int, arg2: Raw, arg3: Raw, arg4: Raw, arg5: Raw),
		"futex" => {
			proto!(Long; addr: Pointer, op: Raw, value: UInt, timeoutOrValue: Raw, addr2: Pointer, value3: UInt)
		}
		"ioctl" => proto!(Int; fd: Fd, request: Raw, arg: Raw),
		"fcntl" => proto!(Int; fd: Fd, cmd: Int, arg: Raw),
		"getdents64" => proto!(Long; fd: Fd, entries: Pointer, size: UInt),
		"getcwd" => proto!(Long; buf: OutCString, size: Size),
		"brk" => proto!(Pointer; addr: Pointer),
		"exit" | "exit_group" => proto!(Void; status: Int),
		"nanosleep" => proto!(Int; requested: Pointer, remaining: Pointer),
		"rt_sigaction" => {
			proto!(Int; signal: Int, action: Pointer, oldAction: Pointer, sigsetSize: Size)
		}
		"tgkill" => proto!(Int; tgid: Int, tid: Int, signal: Int),
		"ptrace" => proto!(Long; request: Raw, pid: Int, addr: Pointer, data: Raw),
		"prlimit64" => proto!(Int; pid: Int, resource: UInt, newLimit: Pointer, oldLimit: Pointer),
		_ => return common(name),
	})
}

pub(super) fn library(module: &str, name: &str, args: &[u64]) -> Option<Prototype> {
	match (module, name) {
		("libdl.so" | "libc.so" | "libdl_android.so", "dlopen") => {
			Some(proto!(Pointer; path: CString, flags: Raw))
		}
		("libdl.so" | "libc.so", "android_dlopen_ext") => {
			Some(proto!(Pointer; path: CString, flags: Raw, info: Pointer))
		}
		("libdl.so" | "libc.so", "dlsym") => {
			Some(proto!(Pointer; handle: Pointer, symbol: CString))
		}
		("libdl.so" | "libc.so", "dlclose") => Some(proto!(Int; handle: Pointer)),
		("libdl.so" | "libc.so", "dlerror") => Some(proto!(CString;)),
		("liblog.so", "__android_log_print") => {
			Some(proto!(Int; priority: Int, tag: CString, format: CString; true))
		}
		("liblog.so", "__android_log_write") => {
			Some(proto!(Int; priority: Int, tag: CString, text: CString))
		}
		("libc.so", _) => super::libc::signature(name, args),
		_ => None,
	}
}
