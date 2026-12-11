use super::{Checked, Effects, Evidence, ParsedRow, Registers, Span};
use smallvec::smallvec;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Op {
	Copy,
	Move,
	Fill,
	Strcpy,
	Strncpy,
	Dup,
	Length,
	BoundedLength,
	Cmp,
	NCmp,
	CaseCmp,
	CaseNCmp,
	MemCmp,
	Chr,
	LastChr,
	Find,
	Atoi,
	Space,
	Scan,
	Fread,
	Fgets,
	Read,
	Readlink,
	Property,
	Malloc,
	Calloc,
	Realloc,
	ProcessInt,
	Errno,
}

#[derive(Clone, Copy)]
pub(in crate::engine::taint) struct Libc {
	pub(super) op: Op,
	pub(super) checked: bool,
	pub(super) source_checked: bool,
}

impl Libc {
	pub fn resolve(row: &ParsedRow) -> Option<Self> {
		let (module, symbol) = row.target.as_deref()?.split_once('!')?;
		if module.rsplit('/').next() != Some("libc.so") {
			return None;
		}
		let internal = symbol.strip_prefix("__");
		let checked = matches!(
			symbol,
			"__memcpy_chk"
				| "__memmove_chk"
				| "__memset_chk"
				| "__strcpy_chk"
				| "__strncpy_chk"
				| "__strncpy_chk2"
				| "__strlen_chk"
				| "__strchr_chk"
				| "__strrchr_chk"
				| "__read_chk"
		);
		let name = if checked {
			internal?.strip_suffix("_chk2").or_else(|| internal?.strip_suffix("_chk"))?
		} else {
			internal
				.and_then(|s| s.strip_suffix("_aarch64").or_else(|| s.strip_suffix("_aarch64_simd")))
				.unwrap_or(symbol)
		};
		use Op::*;
		let op = match name {
			"memcpy" => Copy,
			"memmove" => Move,
			"memset" => Fill,
			"strcpy" => Strcpy,
			"strncpy" => Strncpy,
			"strdup" => Dup,
			"strlen" => Length,
			"strnlen" => BoundedLength,
			"strcmp" => Cmp,
			"strncmp" => NCmp,
			"memcmp" => MemCmp,
			"strcasecmp" => CaseCmp,
			"strncasecmp" => CaseNCmp,
			"strchr" => Chr,
			"strrchr" => LastChr,
			"strstr" => Find,
			"atoi" => Atoi,
			"isspace" => Space,
			"sscanf" => Scan,
			"fread" => Fread,
			"fgets" => Fgets,
			"read" | "pread" | "pread64" => Read,
			"readlink" => Readlink,
			"__system_property_get" => Property,
			"malloc" => Malloc,
			"calloc" => Calloc,
			"realloc" => Realloc,
			"getuid" | "getpid" | "getgid" | "gettid" | "getppid" | "geteuid" | "getegid" | "getpagesize" => {
				ProcessInt
			}
			"__errno" => Errno,
			_ => return None,
		};
		Some(Self { op, checked, source_checked: symbol == "__strncpy_chk2" })
	}
}

pub(super) struct LibcCall<'a, 'b> {
	pub(super) routine: Libc,
	pub(super) evidence: &'b Evidence<'a>,
}

impl LibcCall<'_, '_> {
	pub(super) fn model(&self, e: &mut Effects, r: &Registers, ret: u64) -> Checked<()> {
		use Op::*;
		let op = self.routine.op;
		if matches!(op, Copy | Move | Fill | Strcpy | Strncpy) && ret != r[0] {
			return Err("Return pointer conflicts with libc contract");
		}

		match op {
			Copy | Move | Fill => {
				if self.routine.checked {
					e.sink(3, 8, "Destination capacity");
					if r[2] > r[3] {
						return Err("Invalid recorded libc copy range");
					}
				}
				e.sink(0, 8, "Destination address");
				e.sink(2, 8, if op == Fill { "Fill length" } else { "Copy length" });
				if op == Fill {
					e.fill(r[0], r[2], Some(Span::reg(1, 1)), "Fill byte")?;
				} else {
					e.sink(1, 8, "Source address");
					e.copy(r[0], r[1], r[2], op == Move)?;
				}
				e.pointer(0);
			}
			Strcpy | Strncpy | Dup => self.string_copy(e, r, ret)?,
			Length | BoundedLength | Cmp | NCmp | CaseCmp | CaseNCmp | MemCmp | Chr | LastChr | Find
			| Atoi => self.string_result(e, r, ret)?,
			Scan => self.scan(e, r, ret)?,
			Space => e.scalar(smallvec![Span::reg(0, 4)], 4, "Character classification"),
			_ => self.system(e, r, ret)?,
		}
		Ok(())
	}
}
