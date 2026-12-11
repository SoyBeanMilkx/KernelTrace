use super::super::flow::{Inputs, Span, Transfer};
use super::effects::{Checked, Effects};
use super::evidence::{address, length};
use super::{LibcCall, Op, Registers};
use smallvec::smallvec;

impl LibcCall<'_, '_> {
	pub(super) fn system(&self, e: &mut Effects, r: &Registers, ret: u64) -> Checked<()> {
		use Op::*;
		match self.routine.op {
			ProcessInt => e.scalar(Inputs::new(), 4, "Process or system value"),
			Errno => e.scalar(Inputs::new(), 8, "Thread-local errno address"),
			Malloc | Calloc | Realloc => {
				let op = self.routine.op;
				if op == Realloc && r[0] != 0 {
					return Err("Previous allocation size was not recorded");
				}
				let size =
					if op == Calloc { r[0].checked_mul(r[1]) } else { Some(r[usize::from(op == Realloc)]) };
				e.sink(u8::from(op == Realloc), 8, "Allocation size");
				if op == Calloc {
					e.sink(1, 8, "Element size");
				}
				e.scalar(Inputs::new(), 8, "Allocator result");
				if ret != 0 {
					e.fill(
						ret,
						size.ok_or("Invalid allocation size")?,
						None,
						if op == Calloc { "Zero-initialized allocation" } else { "Uninitialized allocation" },
					)?;
				}
			}
			Fread => {
				let (size, count) = (r[1], r[2]);
				if ret > count || size == 0 && ret != 0 {
					return Err("Invalid fread element count");
				}
				if ret < count && size > 1 {
					return Err("Partial final fread element has unknown byte count");
				}
				e.sink(0, 8, "Destination address");
				e.sink(3, 8, "File stream");
				e.fill(r[0], ret.checked_mul(size).ok_or("Invalid fread range")?, None, "File stream bytes")?;
				e.scalar(smallvec![Span::reg(1, 8), Span::reg(2, 8)], 8, "");
				if !e.forward && size != 0 && count != 0 {
					e.flows.push(Transfer::value(Inputs::new(), Span::reg(0, 8), "File stream read count"));
				}
			}
			Fgets => {
				let size = r[1] as i32;
				if size <= 0 || ret == 0 || ret != r[0] {
					return Err("fgets output extent is unknown");
				}
				e.sink(0, 8, "Destination address");
				e.sink(1, 4, "Buffer capacity");
				e.sink(2, 8, "File stream");
				e.pointer(0);
				if e.live.has_memory() {
					let n = length(r[0], size as u64 - 1, |a| {
						self.evidence.post(a).ok_or("fgets output bytes were not recorded")
					})?;
					if n + 1 < size as u64
						&& !(n > 0 && self.evidence.post(address(r[0], n - 1)?) == Some(b'\n'))
					{
						return Err("Cannot distinguish embedded NUL from end of fgets output");
					}
					e.fill(r[0], n, None, "File stream bytes")?;
					e.fill(address(r[0], n)?, 1, None, "String terminator")?;
				}
			}
			Read | Readlink | Property => {
				let op = self.routine.op;
				let n = if op == Property { i64::from(ret as i32) } else { ret as i64 };
				if n < 0 || op == Property && n == 0 {
					return Err("External input call has no confirmed output");
				}
				if op != Property && (n as u64 > r[2] || self.routine.checked && r[2] > r[3]) {
					return Err("External input exceeds recorded capacity");
				}
				e.sink(
					0,
					if op == Read { 4 } else { 8 },
					if op == Read { "File descriptor" } else { "Lookup key address" },
				);
				e.sink(1, 8, "Destination address");
				let source = match op {
					Read => "File descriptor bytes",
					Readlink => "Symbolic link contents",
					_ => "System property value",
				};
				e.fill(r[1], n as u64, None, source)?;
				if op == Property {
					e.fill(address(r[1], n as u64)?, 1, None, "String terminator")?;
				} else {
					e.sink(2, 8, "Buffer capacity");
				}
				e.scalar(Inputs::new(), if op == Property { 4 } else { 8 }, "External input byte count");
				if op != Property && n as u64 == r[2] {
					e.scalar(smallvec![Span::reg(2, 8)], 8, "");
				}
			}
			_ => unreachable!(),
		}
		Ok(())
	}
}
