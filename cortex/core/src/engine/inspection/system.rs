use super::prototype::{Kind, Prototype, proto};

fn common(name: &str) -> Option<Prototype> {
	Some(match name {
		"read" | "write" => proto!(Long; fd: Fd, buf: Pointer, count: Size),
		"pread64" | "pwrite64" => proto!(Long; fd: Fd, buf: Pointer, count: Size, offset: Long),
		"readv" | "writev" => proto!(Long; fd: Fd, iov: Pointer, count: Int),
		"close" | "fsync" | "fdatasync" | "fchdir" => proto!(Int; fd: Fd),
		"lseek" => proto!(Long; fd: Fd, offset: Long, whence: Int),
		"mmap" | "mmap64" => {
			proto!(Pointer; addr: Pointer, length: Size, prot: Protection, flags: Raw, fd: Fd, offset: Long)
		}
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
		("libc.so", _) => libc(name, args),
		_ => None,
	}
}

fn libc(name: &str, args: &[u64]) -> Option<Prototype> {
	let name = name
		.strip_prefix("__")
		.and_then(|s| s.strip_suffix("_aarch64"))
		.unwrap_or(name);
	let with_mode = |i| {
		args.get(i)
			.is_some_and(|&f| f & 0x40 != 0 || f & 0x404000 == 0x404000)
	};
	Some(match name {
		"open" | "open64" if with_mode(1) => {
			proto!(Fd; path: CString, flags: OpenFlags, mode: Mode)
		}
		"open" | "open64" | "__open_2" => proto!(Fd; path: CString, flags: OpenFlags),
		"openat" | "openat64" if with_mode(2) => {
			proto!(Fd; dirfd: DirFd, path: CString, flags: OpenFlags, mode: Mode)
		}
		"openat" | "openat64" | "__openat_2" => {
			proto!(Fd; dirfd: DirFd, path: CString, flags: OpenFlags)
		}
		"fopen" | "fopen64" => proto!(Pointer; path: CString, mode: CString),
		"fclose" | "fileno" | "feof" | "ferror" => proto!(Int; stream: Pointer),
		"fgets" => proto!(Pointer; buf: OutCString, size: Int, stream: Pointer),
		"fread" | "fwrite" => proto!(Size; buf: Pointer, size: Size, count: Size, stream: Pointer),
		"fseek" => proto!(Int; stream: Pointer, offset: Long, whence: Int),
		"ftell" => proto!(Long; stream: Pointer),
		"__vsprintf_chk" => {
			proto!(Int; buf: OutCString, flags: Int, capacity: Size, format: CString, args: Pointer)
		}
		"__vsnprintf_chk" => {
			proto!(Int; buf: OutCString, size: Size, flags: Int, capacity: Size, format: CString, args: Pointer)
		}
		"__memcpy_chk" | "__memmove_chk" => {
			proto!(Pointer; dest: Pointer, src: Pointer, size: Size, capacity: Size)
		}
		"__memset_chk" => proto!(Pointer; dest: Pointer, byte: Int, size: Size, capacity: Size),
		"sscanf" => proto!(Int; input: CString, format: CString; true),
		"sprintf" => proto!(Int; buf: OutCString, format: CString; true),
		"snprintf" => proto!(Int; buf: OutCString, size: Size, format: CString; true),
		"strcmp" | "strcasecmp" => proto!(Int; left: CString, right: CString),
		"strstr" | "strcasestr" => proto!(Pointer; haystack: CString, needle: CString),
		"strchr" | "strrchr" => proto!(Pointer; string: CString, character: Int),
		"strlen" => proto!(Size; string: CString),
		"strdup" | "getenv" => proto!(CString; string: CString),
		"strcpy" | "strcat" => proto!(Pointer; dest: OutCString, src: CString),
		"strtol" => proto!(Long; string: CString, end: Pointer, base: Int),
		"memcpy" | "memmove" => proto!(Pointer; dest: Pointer, src: Pointer, size: Size),
		"memset" => proto!(Pointer; dest: Pointer, byte: Int, size: Size),
		"memcmp" | "strncmp" | "strncasecmp" => {
			proto!(Int; left: Pointer, right: Pointer, size: Size)
		}
		"malloc" => proto!(Pointer; size: Size),
		"calloc" => proto!(Pointer; count: Size, size: Size),
		"realloc" => proto!(Pointer; ptr: Pointer, size: Size),
		"free" => proto!(Void; ptr: Pointer),
		"__system_property_get" => proto!(Int; name: CString, value: OutCString),
		"__system_property_find" => proto!(Pointer; name: CString),
		"getpagesize" => proto!(Int;),
		"access" => proto!(Int; path: CString, mode: Raw),
		"stat" | "lstat" => proto!(Int; path: CString, stat: Pointer),
		"readlink" => proto!(Long; path: CString, buf: OutSizedStr, size: Size),
		"realpath" => proto!(CString; path: CString, resolved: OutCString),
		"pthread_create" => {
			proto!(Int; thread: Pointer, attr: Pointer, start: Pointer, arg: Pointer)
		}
		"pthread_join" => proto!(Int; thread: Raw, result: Pointer),
		"pthread_mutex_lock" | "pthread_mutex_unlock" => proto!(Int; mutex: Pointer),
		_ => return common(name),
	})
}
