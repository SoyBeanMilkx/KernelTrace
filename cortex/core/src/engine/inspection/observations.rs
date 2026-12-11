use crate::model::TraceStep;

pub(super) struct Write {
	pub step: u64,
	addr: u64,
	len: u64,
	bytes: Option<[u8; 8]>,
}

impl Write {
	pub fn apply(&self, base: u64, cells: &mut [(Option<u8>, u64)]) {
		let Some(end) = base.checked_add(cells.len() as u64) else {
			return;
		};
		let lo = self.addr.max(base);
		let hi = self.addr.saturating_add(self.len).min(end);
		for address in lo..hi {
			let cell = &mut cells[(address - base) as usize];
			if cell.1 <= self.step {
				*cell = (
					self.bytes.map(|v| v[((address - self.addr) % 8) as usize]),
					self.step,
				);
			}
		}
	}
}

// Skipped callees can overwrite an entire buffer with no individual store in a KTR.
fn library_write(row: &TraceStep, ret: Option<u64>) -> Option<(u64, u64, Option<u8>)> {
	let r = &row.regs;
	let target = row.call_target.as_deref().unwrap_or("");
	let n = target.strip_prefix("libc.so!")?.rsplit('!').next()?;
	let returned = || ret.filter(|v| (*v as i64) >= 0);
	Some(match n {
		"memset" | "__memset_aarch64" | "__memset_chk" => (r[0], r[2], Some(r[1] as u8)),
		"memcpy" | "memmove" | "__memcpy_aarch64" | "__memmove_aarch64" | "__memcpy_chk" => {
			(r[0], r[2], None)
		}
		"sprintf" | "vsprintf" | "__sprintf_chk" | "__vsprintf_chk" => {
			(r[0], returned()?.saturating_add(1), None)
		}
		"snprintf" | "vsnprintf" | "__snprintf_chk" | "__vsnprintf_chk" => {
			(r[0], r[1].min(returned()?.saturating_add(1)), None)
		}
		"read" | "pread" | "pread64" | "__read_chk" => (r[1], r[2].min(returned()?), None),
		"readlink" => (r[1], r[2].min(returned()?), None),
		"readlinkat" => (r[2], r[3].min(returned()?), None),
		"fread" => (r[0], r[1].saturating_mul(returned()?), None),
		"__system_property_get" => (r[1], returned()?.saturating_add(1), None),
		"strncpy" | "__strncpy_chk" => (r[0], r[2], None),
		"fgets" if ret.is_some_and(|v| v != 0) => (r[0], r[1], None),
		_ => return None,
	})
}

pub(super) fn writes(rows: &[TraceStep]) -> Vec<Write> {
	let mut out = Vec::new();
	let mut lanes = [[None::<u64>; 2]; 32];
	for (i, row) in rows.iter().enumerate() {
		let op = row.insn;
		let rd = (op & 31) as usize;
		let rn = ((op >> 5) & 31) as usize;
		let gp = if rn == 31 { 0 } else { row.regs[rn] };
		let mut vector = |reg: usize, address: u64| {
			for (lane, &value) in lanes[reg].iter().enumerate() {
				out.push(Write {
					step: row.step,
					addr: address.wrapping_add(lane as u64 * 8),
					len: 8,
					bytes: value.map(u64::to_le_bytes),
				});
			}
		};
		if op & 0xffff_fc00 == 0x9e67_0000 {
			lanes[rd] = [Some(gp), Some(0)]; // FMOV Dd, Xn
		} else if op & 0xffef_fc00 == 0x4e08_1c00 {
			lanes[rd][((op >> 20) & 1) as usize] = Some(gp); // INS Vd.D[lane], Xn
		} else if op & 0xffc0_0000 == 0x3d80_0000 {
			vector(
				rd,
				row.regs[rn].wrapping_add(u64::from((op >> 10) & 4095) * 16),
			);
		} else if op & 0xffe0_0000 == 0x3c80_0000 {
			let displacement = if (op >> 10) & 3 == 1 {
				0
			} else {
				i64::from((op << 11) as i32 >> 23)
			};
			vector(rd, row.regs[rn].wrapping_add_signed(displacement));
		} else if op & 0xfe40_0000 == 0xac00_0000 {
			let displacement = if (op >> 23) & 3 == 1 {
				0
			} else {
				i64::from((op << 10) as i32 >> 25) * 16
			};
			let base = row.regs[rn].wrapping_add_signed(displacement);
			vector(rd, base);
			vector(((op >> 10) & 31) as usize, base.wrapping_add(16));
		} else if row.call_target.is_some()
			|| op & 0x0e00_0000 == 0x0e00_0000
			|| (op & 0x0a00_0000 == 0x0800_0000 && op & (1 << 26) != 0)
		{
			lanes.fill([None; 2]);
		}
		let next = rows
			.get(i + 1)
			.filter(|n| n.invocation_id == row.invocation_id);
		let ret = next.map(|n| n.regs[0]);
		let write = library_write(row, ret).or_else(|| {
			let svc = row.svc.as_ref()?;
			let size = svc.ret.filter(|v| (*v as i64) > 0)?;
			match svc.name.as_str() {
				"read" | "pread64" => Some((svc.args[1], size, None)),
				"readlinkat" => Some((svc.args[2], size, None)),
				"getrandom" => Some((svc.args[0], size, None)),
				_ => None,
			}
		});
		if let Some((addr, len, byte)) = write {
			out.push(Write {
				step: row.step,
				addr,
				len,
				bytes: byte.map(|b| [b; 8]),
			});
		}
	}
	out
}
