use super::{AccessKind, KTRACE_REG_COUNT, MemAccess, base_reg, literal_address, pair_address, single_address};

pub(super) fn decode(pc: u64, insn: u32, regs: &[u64; KTRACE_REG_COUNT]) -> Option<Vec<MemAccess>> {
	let class = (insn >> 28) & 3;
	let opc = insn >> 30;
	let load = class == 1 || insn & (1 << 22) != 0;
	let (addr, width, count) = match class {
		0 => {
			let (width, count) = structure(insn, load)?;
			let base = base_reg(regs, ((insn >> 5) & 31) as usize);
			(base, width, count)
		}
		1 if opc < 3 => (literal_address(pc, insn), 4 << opc, 1),
		2 if opc < 3 => {
			if load && (insn >> 10) & 31 == insn & 31 {
				return None;
			}
			(pair_address(insn, regs, opc + 2), 4 << opc, 2)
		}
		3 => {
			let scale = opc | ((insn >> 21) & 4);
			if scale > 4 {
				return None;
			}
			(single_address(insn, regs, scale)?, 1 << scale, 1)
		}
		_ => return None,
	};
	let kind = if load { AccessKind::Read } else { AccessKind::Write };
	let size = width.min(8);
	Some(
		(0..count * (width / size))
			.map(|i| MemAccess {
				kind,
				addr: addr.wrapping_add(u64::from(i * size)),
				size,
				value: None,
			})
			.collect(),
	)
}

fn structure(insn: u32, load: bool) -> Option<(u8, u8)> {
	if insn & (1 << 23) == 0 && insn & 0x001f_0000 != 0 {
		return None;
	}
	let size = (insn >> 10) & 3;
	let r = ((insn >> 21) & 1) as u8;
	if insn & (1 << 24) == 0 {
		let opcode = (insn >> 12) & 15;
		let q = insn >> 30;
		if r != 0 || (q == 0 && size == 3 && matches!(opcode, 0 | 4 | 8)) {
			return None;
		}
		let count = match opcode {
			7 => 1,
			8 | 10 => 2,
			4 | 6 => 3,
			0 | 2 => 4,
			_ => return None,
		};
		return Some((8 << q, count));
	}
	let s = insn & (1 << 12) != 0;
	let width = match (insn >> 14) & 3 {
		0 => 1,
		1 if size & 1 == 0 => 2,
		2 if size == 0 => 4,
		2 if size == 1 && !s => 8,
		3 if load && !s => 1 << size,
		_ => return None,
	};
	let count = 1 + r + ((insn >> 12) & 2) as u8;
	Some((width, count))
}
