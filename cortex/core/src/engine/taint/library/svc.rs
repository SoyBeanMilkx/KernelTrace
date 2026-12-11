use super::{Checked, Effects, Evidence, Inputs, Span, SvcInfo};
use smallvec::smallvec;

pub(super) fn supported(number: u32) -> bool {
	matches!(number, 56 | 57 | 63 | 78 | 172)
}

pub(super) fn model(
	s: &SvcInfo,
	ret: u64,
	evidence: &Evidence,
	e: &mut Effects,
) -> Checked<Option<&'static str>> {
	let a = &s.args;
	let failed = ret >= (-4095_i64) as u64;
	match s.number {
		172 => e.scalar(Inputs::new(), 8, "Kernel process ID"),
		57 => e.query(&[], smallvec![Span::reg(0, 4)], 8, "Kernel close status")?,
		56 | 78 => {
			let open = s.number == 56;
			let (n, complete) = evidence.string_prefix(a[1]);
			let mut inputs = smallvec![Span::reg(1, 8)];
			if evidence.incoming(a[1]).ok() != Some(b'/') {
				inputs.push(Span::reg(0, 4));
			}
			if open {
				inputs.push(Span::reg(2, 4));
				if a[2] & 0x40 != 0 || a[2] & 0x410000 == 0x410000 {
					e.sink(3, 4, "File creation mode");
				}
			} else {
				e.sink(2, 8, "Destination address");
				inputs.push(Span::reg(3, 8));
				if !failed {
					if ret > a[3] {
						return Err("readlinkat exceeds its buffer capacity");
					}
					e.fill(a[2], ret, None, "Kernel symbolic link contents")?;
				}
			}
			let source = match (complete, failed, open) {
				(false, _, _) => "Kernel result; path partially recorded",
				(_, true, _) => "Kernel errno",
				(_, _, true) => "Kernel-assigned file descriptor",
				_ => "Kernel link length",
			};
			e.query(&[(a[1], n)], inputs, 8, source)?;
		}
		63 => {
			e.sink(1, 8, "Destination address");
			if !failed {
				if ret > a[2] {
					return Err("read exceeds its buffer capacity");
				}
				e.fill(a[1], ret, None, "File descriptor bytes")?;
			}
			e.query(
				&[],
				smallvec![Span::reg(0, 4), Span::reg(2, 8)],
				8,
				if failed { "Kernel errno" } else { "Kernel read count" },
			)?;
		}
		_ => unreachable!(),
	}
	if ret == (-14_i64) as u64 && matches!(s.number, 63 | 78) {
		let buf = if s.number == 63 { 1 } else { 2 };
		let base = a[buf];
		let len = a[buf + 1];
		if e.live.has_memory()
			&& (base.checked_add(len).is_none() || !e.live.memory_spans(base, len).is_empty())
		{
			return Ok(Some("Faulting kernel copy; written extent unknown"));
		}
	}
	Ok(None)
}
