use super::prototype::{Kind, Prototype, proto};

fn implementation(name: &str) -> &str {
	let Some((base, suffix)) = name.strip_prefix("__").and_then(|s| s.split_once("_aarch64")) else {
		return name;
	};
	match suffix {
		"" | "_simd" | "_nt" | "_mops" | "_sve" | "_sve2" => base,
		_ => name,
	}
}

fn fcntl(command: Option<i32>) -> Prototype {
	match command {
		Some(1 | 3 | 9 | 11 | 1025 | 1032 | 1034) => proto!(Int; fd: Fd, cmd: Int),
		Some(0 | 1030) => proto!(Fd; fd: Fd, cmd: Int, minFd: Int),
		Some(2 | 4) => proto!(Int; fd: Fd, cmd: Int, flags: Int),
		Some(5..=7 | 12..=14 | 36..=38) => proto!(Int; fd: Fd, cmd: Int, lock: Pointer),
		Some(8 | 10 | 1024 | 1031 | 1033) => proto!(Int; fd: Fd, cmd: Int, arg: Int),
		_ => proto!(Int; fd: Fd, cmd: Int; true),
	}
}

pub(super) fn signature(name: &str, args: &[u64]) -> Option<Prototype> {
	let name = implementation(name);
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
		"fcntl" | "fcntl64" => fcntl(args.get(1).map(|&v| v as i32)),
		"opendir" => proto!(Pointer; path: CString),
		"fdopendir" => proto!(Pointer; fd: Fd),
		"readdir" | "readdir64" => proto!(Pointer; dir: Pointer),
		"closedir" => proto!(Int; dir: Pointer),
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
		"vsprintf" => proto!(Int; buf: OutCString, format: CString, args: Pointer),
		"vsnprintf" => proto!(Int; buf: OutCString, size: Size, format: CString, args: Pointer),
		"sscanf" => proto!(Int; input: CString, format: CString; true),
		"sprintf" => proto!(Int; buf: OutCString, format: CString; true),
		"snprintf" => proto!(Int; buf: OutCString, size: Size, format: CString; true),
		"strcmp" | "strcasecmp" => proto!(Int; left: CString, right: CString),
		"strstr" | "strcasestr" => proto!(Pointer; haystack: CString, needle: CString),
		"strchr" | "strrchr" => proto!(Pointer; string: CString, character: Int),
		"strlen" => proto!(Size; string: CString),
		"__strlen_chk" => proto!(Size; string: CString, capacity: Size),
		"strnlen" => proto!(Size; string: Pointer, maxLen: Size),
		"strncpy" => proto!(Pointer; dest: Pointer, src: Pointer, size: Size),
		"strtok_r" => proto!(CString; string: CString, delim: CString, savePtr: Pointer),
		"atoi" => proto!(Int; string: CString),
		"atol" | "atoll" => proto!(Long; string: CString),
		"strtod" | "strtof" | "strtold" => proto!(Fp; string: CString, end: Pointer),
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
		"getpagesize" | "rand" => proto!(Int;),
		"random" | "lrand48" | "mrand48" => proto!(Long;),
		"srand" | "srandom" => proto!(Void; seed: UInt),
		"srand48" => proto!(Void; seed: Long),
		"time" => proto!(Long; tloc: Pointer),
		"__errno" => proto!(Pointer;),
		"access" => proto!(Int; path: CString, mode: Raw),
		"stat" | "lstat" => proto!(Int; path: CString, stat: Pointer),
		"readlink" => proto!(Long; path: CString, buf: OutSizedStr, size: Size),
		"realpath" => proto!(CString; path: CString, resolved: OutCString),
		_ if name.starts_with("pthread_") => return pthread(name),
		_ => return super::system::common(name),
	})
}

fn pthread(name: &str) -> Option<Prototype> {
	Some(match name {
		"pthread_create" => proto!(Int; thread: Pointer, attr: Pointer, start: Pointer, arg: Pointer),
		"pthread_join" => proto!(Int; thread: Thread, result: Pointer),
		"pthread_self" => proto!(Thread;),
		"pthread_attr_init" | "pthread_attr_destroy" | "pthread_mutexattr_init" | "pthread_mutexattr_destroy"
		| "pthread_condattr_init" | "pthread_condattr_destroy" | "pthread_rwlockattr_init" | "pthread_rwlockattr_destroy" => {
			proto!(Int; attr: Pointer)
		}
		"pthread_attr_setdetachstate" => proto!(Int; attr: Pointer, state: Int),
		"pthread_mutexattr_settype" => proto!(Int; attr: Pointer, type: Int),
		"pthread_mutex_init" => proto!(Int; mutex: Pointer, attr: Pointer),
		"pthread_mutex_lock" | "pthread_mutex_trylock" | "pthread_mutex_unlock" | "pthread_mutex_destroy" => {
			proto!(Int; mutex: Pointer)
		}
		"pthread_cond_init" => proto!(Int; cond: Pointer, attr: Pointer),
		"pthread_cond_signal" | "pthread_cond_broadcast" | "pthread_cond_destroy" => proto!(Int; cond: Pointer),
		"pthread_cond_wait" => proto!(Int; cond: Pointer, mutex: Pointer),
		"pthread_cond_timedwait" => proto!(Int; cond: Pointer, mutex: Pointer, timeout: Pointer),
		"pthread_rwlock_init" => proto!(Int; rwlock: Pointer, attr: Pointer),
		"pthread_rwlock_rdlock" | "pthread_rwlock_wrlock" | "pthread_rwlock_unlock" | "pthread_rwlock_destroy"
		| "pthread_rwlock_tryrdlock" | "pthread_rwlock_trywrlock" => proto!(Int; rwlock: Pointer),
		"pthread_key_create" => proto!(Int; key: Pointer, destructor: Pointer),
		"pthread_key_delete" => proto!(Int; key: Int),
		"pthread_getspecific" => proto!(Pointer; key: Int),
		"pthread_setspecific" => proto!(Int; key: Int, value: Pointer),
		_ => return None,
	})
}
