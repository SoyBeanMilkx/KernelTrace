#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
	Raw,
	Thread,
	Pointer,
	JObject,
	JClass,
	JString,
	JArray,
	JObjectArray,
	JThrowable,
	JWeak,
	JMethodId,
	JFieldId,
	JSize,
	CString,
	Utf,
	OutCString,
	OutUtf,
	OutSizedStr,
	Bool,
	I8,
	I16,
	U16,
	Int,
	UInt,
	Long,
	Size,
	Fp,
	Void,
	Fd,
	DirFd,
	OpenFlags,
	Protection,
	Mode,
	Version,
	Status,
}

impl Kind {
	pub fn handle(self) -> Option<Self> {
		use Kind::*;
		match self {
			JObject | JClass | JString | JArray | JObjectArray | JThrowable | JWeak => Some(JObject),
			JMethodId | JFieldId => Some(self),
			_ => None,
		}
	}

	pub fn type_name(self) -> Option<&'static str> {
		use Kind::*;
		Some(match self {
			Raw => return None,
			Thread => "pthread_t",
			Pointer => "Pointer",
			JObject => "jobject",
			JClass => "jclass",
			JString => "jstring",
			JArray => "jarray",
			JObjectArray => "jobjectArray",
			JThrowable => "jthrowable",
			JWeak => "jweak",
			JMethodId => "jmethodID",
			JFieldId => "jfieldID",
			JSize => "jsize",
			CString => "C string",
			Utf => "Modified UTF-8 string",
			OutCString => "Output C string",
			OutUtf => "Output modified UTF-8 string",
			OutSizedStr => "Output buffer",
			Bool => "jboolean",
			I8 => "int8_t",
			I16 => "int16_t",
			U16 => "uint16_t",
			Int => "int",
			UInt => "unsigned int",
			Long => "int64_t",
			Size => "size_t",
			Fp => "Floating point",
			Void => "void",
			Fd => "File descriptor",
			DirFd => "Directory file descriptor",
			OpenFlags => "Open flags",
			Protection => "Memory protection flags",
			Mode => "mode_t",
			Version => "JNI version",
			Status => "JNI status",
		})
	}
}

#[derive(Clone, Copy)]
pub(super) struct Prototype {
	pub args: &'static [(&'static str, Kind)],
	pub result: Kind,
	pub variadic: bool,
}

macro_rules! proto {
	($result:ident; $($name:ident : $kind:ident),* $(; $var:literal)?) => {
		Prototype { args: &[$((stringify!($name), Kind::$kind)),*],
			result: Kind::$result, variadic: false $(|| $var)? }
	};
}
pub(super) use proto;

pub(super) fn scalar(kind: Kind, v: u64) -> String {
	use Kind::*;
	match kind {
		JObject | JClass | JString | JArray | JObjectArray | JThrowable | JWeak | JMethodId | JFieldId
		| Pointer | CString | Utf | OutCString | OutUtf | OutSizedStr if v == 0 => "NULL".into(),
		Raw | Thread | JObject | JClass | JString | JArray | JObjectArray | JThrowable | JWeak | JMethodId
		| JFieldId | Pointer | CString | Utf | OutCString | OutUtf | OutSizedStr => format!("{v:#x}"),
		Bool => (v as u8 != 0).to_string(),
		JSize | Int | Fd | DirFd => {
			if kind == DirFd && v as i32 == -100 {
				"AT_FDCWD".into()
			} else {
				(v as i32).to_string()
			}
		}
		I8 => (v as i8).to_string(),
		I16 => (v as i16).to_string(),
		U16 => (v as u16).to_string(),
		UInt => (v as u32).to_string(),
		Long => (v as i64).to_string(),
		Size => v.to_string(),
		Mode => format!("{:04o}", v as u32),
		Version => format!("{:#x}", v as u32),
		Status => match v as i32 {
			0 => "JNI_OK (0)".into(),
			-1 => "JNI_ERR (−1)".into(),
			-2 => "JNI_EDETACHED (−2)".into(),
			-3 => "JNI_EVERSION (−3)".into(),
			-4 => "JNI_ENOMEM (−4)".into(),
			-5 => "JNI_EEXIST (−5)".into(),
			-6 => "JNI_EINVAL (−6)".into(),
			n => n.to_string(),
		},
		OpenFlags => {
			let access = ["O_RDONLY", "O_WRONLY", "O_RDWR", "O_ACCMODE"][(v & 3) as usize];
			flags(
				v as u32 & !3,
				access,
				&[
					(64, "O_CREAT"),
					(128, "O_EXCL"),
					(256, "O_NOCTTY"),
					(512, "O_TRUNC"),
					(1024, "O_APPEND"),
					(2048, "O_NONBLOCK"),
					(0x404000, "O_TMPFILE"),
					(0x101000, "O_SYNC"),
					(0x1000, "O_DSYNC"),
					(0x4000, "O_DIRECTORY"),
					(0x8000, "O_NOFOLLOW"),
					(0x10000, "O_DIRECT"),
					(0x20000, "O_LARGEFILE"),
					(0x40000, "O_NOATIME"),
					(0x200000, "O_PATH"),
					(0x80000, "O_CLOEXEC"),
				],
			)
		}
		Protection => {
			if v == 0 {
				"PROT_NONE".into()
			} else {
				flags(
					v as u32,
					"",
					&[(1, "PROT_READ"), (2, "PROT_WRITE"), (4, "PROT_EXEC")],
				)
			}
		}
		Fp => "FP register not recorded".into(),
		Void => "void".into(),
	}
}

fn flags(mut bits: u32, initial: &str, names: &[(u32, &str)]) -> String {
	let mut parts = Vec::new();
	if !initial.is_empty() {
		parts.push(initial.to_string());
	}
	for &(mask, name) in names {
		if bits & mask == mask {
			parts.push(name.to_string());
			bits &= !mask;
		}
	}
	if bits != 0 {
		parts.push(format!("{bits:#x}"));
	}
	parts.join(" | ")
}
