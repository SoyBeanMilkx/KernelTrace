use super::super::flow::{Inputs, Span};
use super::effects::{Checked, Effects, MAX_EXPANSION};
use super::evidence::{address, length};
use super::{LibcCall, Op, Registers};
use smallvec::smallvec;

impl LibcCall<'_, '_> {
	pub(super) fn string_copy(&self, e: &mut Effects, r: &Registers, ret: u64) -> Checked<()> {
		let dup = self.routine.op == Op::Dup;
		let bounded = self.routine.op == Op::Strncpy;
		let (dst, src) = if dup { (ret, r[0]) } else { (r[0], r[1]) };
		e.sink(if dup { 0 } else { 1 }, 8, "Source address");
		if dup {
			e.scalar(Inputs::new(), 8, "Allocator result");
			if ret == 0 {
				return Ok(());
			}
		} else {
			e.sink(0, 8, "Destination address");
			e.pointer(0);
		}
		let limit = if bounded {
			e.sink(2, 8, "Copy bound");
			r[2]
		} else {
			u64::MAX
		};
		let cap = if bounded { 3 } else { 2 };
		if self.routine.checked {
			e.sink(cap, 8, "Destination capacity");
		}
		if self.routine.source_checked {
			e.sink(4, 8, "Source capacity");
		}
		if !e.live.has_memory() {
			return Ok(());
		}
		let n = length(src, limit, |a| {
			let output = self.evidence.post(address(dst, a - src)?);
			match (self.evidence.byte(a), output) {
				(Ok(b), Some(out)) if b != out => Err("Copied bytes conflict with recorded destination"),
				(Ok(b), _) | (_, Some(b)) => Ok(b),
				(Err(reason), None) => Err(reason),
			}
		})?;
		let copied = n + u64::from(n < limit);
		let written = if bounded { limit } else { copied };
		if self.routine.checked && written > r[cap as usize] || self.routine.source_checked && copied > r[4] {
			return Err("String copy exceeds recorded capacity");
		}
		if copied != 0 && ((src >= dst && src - dst < written) || (dst >= src && dst - src < copied)) {
			return Err("Overlapping source and destination in libc string copy");
		}
		e.copy(dst, src, copied, false)?;
		if written > copied {
			e.fill(address(dst, copied)?, written - copied, None, "NUL padding")?;
		}
		Ok(())
	}

	fn compare_len(&self, r: &Registers, ret: i32) -> Checked<u64> {
		use Op::*;
		let op = self.routine.op;
		let binary = op == MemCmp;
		let bounded = matches!(op, NCmp | CaseNCmp | MemCmp);
		let limit = if bounded { r[2] } else { u64::MAX };
		if limit == 0 {
			return if ret == 0 { Ok(0) } else { Err("Comparison conflicts with zero bound") };
		}
		if ret == 0 {
			if binary {
				return Ok(limit);
			}
			// Equality proves both inputs have the same length up to the bound, even if only one was captured.
			let n = length(r[0], limit, |a| self.evidence.byte(a))
				.or_else(|_| length(r[1], limit, |a| self.evidence.byte(a)))?;
			return Ok(n + u64::from(n < limit));
		}
		if limit == 1 {
			return Ok(1);
		}
		for i in 0..limit.min(MAX_EXPANSION) {
			let mut a = self.evidence.byte(address(r[0], i)?)?;
			let mut b = self.evidence.byte(address(r[1], i)?)?;
			if matches!(op, CaseCmp | CaseNCmp) {
				if !a.is_ascii() || !b.is_ascii() {
					return Err("Case comparison depends on unrecorded locale");
				}
				a = a.to_ascii_lowercase();
				b = b.to_ascii_lowercase();
			}
			if a != b && a.cmp(&b) == ret.cmp(&0) {
				return Ok(i + 1);
			}
			if a != b || !binary && a == 0 {
				return Err("Argument bytes conflict with comparison result");
			}
		}
		Err("First differing byte could not be established")
	}

	fn atoi_len(&self, base: u64, ret: i32) -> Checked<u64> {
		let mut i = 0;
		let next = |i| {
			if i < MAX_EXPANSION {
				self.evidence.byte(address(base, i)?)
			} else {
				Err("Integer input exceeds evidence limit")
			}
		};
		let mut b = next(i)?;
		while matches!(b, b' ' | 9..=13) {
			i += 1;
			b = next(i)?;
		}
		let neg = b == b'-';
		if neg || b == b'+' {
			i += 1;
			b = next(i)?;
		}
		let mut value = 0i32;
		while b.is_ascii_digit() {
			let d = i32::from(b - b'0');
			value = value
				.checked_mul(10)
				.and_then(|v| v.checked_add(if neg { -d } else { d }))
				.ok_or("Integer conversion overflow")?;
			i += 1;
			b = next(i)?;
		}
		if value != ret {
			return Err("Argument bytes conflict with atoi result");
		}
		Ok(i + 1)
	}

	pub(super) fn string_result(&self, e: &mut Effects, r: &Registers, ret: u64) -> Checked<()> {
		use Op::*;
		let op = self.routine.op;
		e.sink(0, 8, "String or buffer address");
		if matches!(op, Cmp | NCmp | CaseCmp | CaseNCmp | MemCmp | Find) {
			e.sink(1, 8, "Second input address");
		}
		if !e.forward && !e.live.tracks(Span::reg(0, 8)) {
			return Ok(());
		}
		let needs_bytes = !e.forward || e.live.has_memory();
		let strlen = |a| length(a, u64::MAX, |p| self.evidence.byte(p));
		match op {
			Length | BoundedLength => {
				let bounded = op == BoundedLength;
				if bounded && ret > r[1] || self.routine.checked && ret >= r[1] {
					return Err("Length conflicts with recorded bound");
				}
				let n = ret.checked_add(u64::from(!bounded || ret < r[1])).ok_or("Invalid string length")?;
				if bounded || self.routine.checked {
					e.sink(1, 8, "String bound");
				}
				let inputs = if bounded && ret == r[1] { smallvec![Span::reg(1, 8)] } else { Inputs::new() };
				e.reduce(&[(r[0], n)], inputs, 8)
			}
			Cmp | NCmp | CaseCmp | CaseNCmp | MemCmp => {
				let bounded = matches!(op, NCmp | CaseNCmp | MemCmp);
				let need_bound = bounded && ret as i32 == 0 && e.live.tracks(Span::reg(2, 8));
				let n = if needs_bytes || need_bound { self.compare_len(r, ret as i32)? } else { 0 };
				if bounded {
					e.sink(2, 8, "Comparison bound");
				}
				let inputs = if bounded && ret as i32 == 0 && n == r[2] {
					smallvec![Span::reg(2, 8)]
				} else {
					Inputs::new()
				};
				e.reduce(&[(r[0], n), (r[1], n)], inputs, 4)
			}
			Atoi => {
				let n = if needs_bytes { self.atoi_len(r[0], ret as i32)? } else { 0 };
				e.reduce(&[(r[0], n)], Inputs::new(), 4)
			}
			Chr | LastChr | Find => {
				let mut ranges = Vec::new();
				let mut inputs = Inputs::new();
				if ret != 0 {
					inputs.push(Span::reg(0, 8));
				}
				let offset = if ret == 0 {
					0
				} else {
					ret.checked_sub(r[0]).ok_or("Search returned a pointer before the input")?
				};
				if op == Find && needs_bytes {
					let needle = strlen(r[1])?;
					ranges.push((r[1], needle + 1));
					if needle == 0 {
						if ret != r[0] {
							return Err("Empty needle conflicts with recorded result");
						}
					} else {
						let read = if ret == 0 {
							strlen(r[0])? + 1
						} else {
							offset.checked_add(needle).ok_or("Search range overflow")?
						};
						ranges.push((r[0], read));
					}
				} else if op != Find {
					inputs.push(Span::reg(1, 1));
					if self.routine.checked {
						e.sink(2, 8, "String capacity");
					}
					if needs_bytes {
						let n = if ret == 0 {
							strlen(r[0])?
						} else if op == LastChr && r[1] as u8 != 0 {
							offset.checked_add(strlen(ret)?).ok_or("Search range overflow")?
						} else {
							offset
						};
						let read = n.checked_add(1).ok_or("Search range overflow")?;
						if self.routine.checked && read > r[2] {
							return Err("Search exceeds recorded capacity");
						}
						ranges.push((r[0], read));
					}
				}
				e.reduce(&ranges, inputs, 8)
			}
			_ => unreachable!(),
		}
	}
}
