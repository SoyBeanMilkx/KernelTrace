use crate::arm64::flow::sign_extend;
use crate::format::KTRACE_REG_COUNT;
use crate::model::{AccessKind, MemAccess};

mod simd;

pub(crate) fn is_simd_memory(insn: u32) -> bool {
	match insn & 0x3e00_0000 {
		0x0c00_0000 => insn >> 31 == 0,
		0x1c00_0000 => insn & (1 << 24) == 0,
		0x2c00_0000 | 0x3c00_0000 => true,
		_ => false,
	}
}

fn base_reg(regs: &[u64; KTRACE_REG_COUNT], rn: usize) -> u64 {
	if rn == 31 { regs[31] } else { regs[rn] }
}

fn gp_reg(regs: &[u64; KTRACE_REG_COUNT], r: usize) -> u64 {
	if r == 31 { 0 } else { regs[r] }
}

fn mask_value(val: u64, size: u8) -> u64 {
	match size {
		1 => val & 0xff,
		2 => val & 0xffff,
		4 => val & 0xffff_ffff,
		_ => val,
	}
}

fn transfer(
	addr: u64,
	size: u8,
	rt: usize,
	store: bool,
	pre: &[u64; KTRACE_REG_COUNT],
	post: Option<&[u64; KTRACE_REG_COUNT]>,
) -> MemAccess {
	let (kind, value) = if store {
		(AccessKind::Write, Some(gp_reg(pre, rt)))
	} else {
		(AccessKind::Read, post.filter(|_| rt != 31).map(|regs| regs[rt]))
	};
	MemAccess {
		kind,
		addr,
		size,
		value: value.map(|v| mask_value(v, size)),
	}
}

fn extend_reg(val: u64, option: u32, shift: u32) -> u64 {
	let extended = match option {
		0b010 => (val as u32) as u64,
		0b011 => val,
		0b110 => ((val as u32) as i32) as i64 as u64,
		0b111 => val,
		_ => val,
	};
	extended.wrapping_shl(shift)
}

pub fn decode_mem_accesses(
	pc: u64,
	insn: u32,
	pre_regs: &[u64; KTRACE_REG_COUNT],
	post_regs: Option<&[u64; KTRACE_REG_COUNT]>,
) -> Vec<MemAccess> {
	if is_simd_memory(insn) {
		return simd::decode(pc, insn, pre_regs).unwrap_or_default();
	}
	let mut out = Vec::new();

	if decode_lse_atomic(insn, pre_regs, post_regs, &mut out) {
		return out;
	}
	if decode_single_reg(insn, pre_regs, post_regs, &mut out) {
		return out;
	}
	if decode_pair(insn, pre_regs, post_regs, &mut out) {
		return out;
	}
	if decode_literal(pc, insn, pre_regs, post_regs, &mut out) {
		return out;
	}
	if decode_exclusive_ordered(insn, pre_regs, post_regs, &mut out) {
		return out;
	}
	out
}

pub(crate) fn single_address(insn: u32, pre_regs: &[u64; KTRACE_REG_COUNT], size_bits: u32) -> Option<u64> {
	let rn = ((insn >> 5) & 0x1f) as usize;
	let base = base_reg(pre_regs, rn);

	Some(if (insn & 0x0100_0000) != 0 {
		let imm12 = ((insn >> 10) & 0xfff) as u64;
		base.wrapping_add(imm12 << size_bits)
	} else if (insn & 0x0020_4c00) == 0x0020_4800 {
		let rm = ((insn >> 16) & 0x1f) as usize;
		let option = (insn >> 13) & 7;
		let s = (insn >> 12) & 1;
		let shift = if s != 0 { size_bits } else { 0 };
		let idx = extend_reg(gp_reg(pre_regs, rm), option, shift);
		base.wrapping_add(idx)
	} else if (insn & 0x0020_0000) == 0 {
		let mode = (insn >> 10) & 3;
		let simm9 = sign_extend(((insn >> 12) & 0x1ff) as u64, 9) as u64;
		match mode {
			0b10 if is_simd_memory(insn) => return None,
			0b00 | 0b10 => base.wrapping_add(simm9),
			0b01 => base,
			0b11 => base.wrapping_add(simm9),
			_ => return None,
		}
	} else {
		return None;
	})
}

fn decode_single_reg(
	insn: u32,
	pre_regs: &[u64; KTRACE_REG_COUNT],
	post_regs: Option<&[u64; KTRACE_REG_COUNT]>,
	out: &mut Vec<MemAccess>,
) -> bool {
	if (insn & 0x3e00_0000) != 0x3800_0000 {
		return false;
	}

	let size_bits = (insn >> 30) & 3;
	let opc = (insn >> 22) & 3;
	let is_store = opc == 0;
	let is_prefetch = size_bits == 3 && opc == 2;
	if is_prefetch || (size_bits == 3 && opc == 3) {
		return false;
	}

	let access_size = 1u8 << size_bits;
	let rt = (insn & 0x1f) as usize;
	let Some(addr) = single_address(insn, pre_regs, size_bits) else {
		return false;
	};

	out.push(transfer(addr, access_size, rt, is_store, pre_regs, post_regs));
	true
}

pub(crate) fn pair_address(insn: u32, regs: &[u64; KTRACE_REG_COUNT], scale: u32) -> u64 {
	let base = base_reg(regs, ((insn >> 5) & 31) as usize);
	if (insn >> 23) & 3 == 1 {
		return base;
	}
	let offset = sign_extend(u64::from((insn >> 15) & 127), 7) << scale;
	base.wrapping_add(offset as u64)
}

fn decode_pair(
	insn: u32,
	pre_regs: &[u64; KTRACE_REG_COUNT],
	post_regs: Option<&[u64; KTRACE_REG_COUNT]>,
	out: &mut Vec<MemAccess>,
) -> bool {
	if (insn & 0x3e00_0000) != 0x2800_0000 {
		return false;
	}
	let opc = (insn >> 30) & 3;
	if opc == 3 {
		return false;
	}
	let l = (insn >> 22) & 1;
	let is_store = l == 0;
	if opc == 1 && is_store {
		return false;
	}
	let access_size: u8 = if opc == 2 { 8 } else { 4 };
	let scale: u32 = if opc == 2 { 3 } else { 2 };

	let rt = (insn & 0x1f) as usize;
	let rt2 = ((insn >> 10) & 0x1f) as usize;
	let addr0 = pair_address(insn, pre_regs, scale);
	let addr1 = addr0.wrapping_add(access_size as u64);

	out.push(transfer(addr0, access_size, rt, is_store, pre_regs, post_regs));
	out.push(transfer(addr1, access_size, rt2, is_store, pre_regs, post_regs));
	true
}

fn literal_address(pc: u64, insn: u32) -> u64 {
	let imm19 = sign_extend(u64::from((insn >> 5) & 0x7_ffff), 19);
	pc.wrapping_add_signed(imm19 << 2)
}

fn decode_literal(
	pc: u64,
	insn: u32,
	pre_regs: &[u64; KTRACE_REG_COUNT],
	post_regs: Option<&[u64; KTRACE_REG_COUNT]>,
	out: &mut Vec<MemAccess>,
) -> bool {
	if (insn & 0x3f00_0000) != 0x1800_0000 {
		return false;
	}
	let opc = (insn >> 30) & 3;
	let access_size: u8 = match opc {
		0 | 2 => 4,
		1 => 8,
		_ => return false,
	};
	let addr = literal_address(pc, insn);
	let rt = (insn & 0x1f) as usize;
	out.push(transfer(addr, access_size, rt, false, pre_regs, post_regs));
	true
}

fn decode_exclusive_ordered(
	insn: u32,
	pre_regs: &[u64; KTRACE_REG_COUNT],
	post_regs: Option<&[u64; KTRACE_REG_COUNT]>,
	out: &mut Vec<MemAccess>,
) -> bool {
	if (insn & 0x3f00_0000) != 0x0800_0000 {
		return false;
	}
	let size_bits = (insn >> 30) & 3;
	let o2 = (insn >> 23) & 1;
	let l = (insn >> 22) & 1;
	let o1 = (insn >> 21) & 1;
	let o0 = (insn >> 15) & 1;
	let rn = ((insn >> 5) & 0x1f) as usize;
	let rt = (insn & 0x1f) as usize;
	let rt2 = ((insn >> 10) & 0x1f) as usize;
	let addr = base_reg(pre_regs, rn);

	if o2 == 1 && o1 == 1 {
		return false;
	}

	let is_pair = o2 == 0 && o1 == 1;
	if is_pair && size_bits < 2 {
		return false;
	}
	let is_ordered = o2 == 1 && o1 == 0;
	if is_ordered && o0 == 0 && ((insn >> 16) & 0x1f) != 0x1f {
		return false;
	}

	let access_size = 1u8 << size_bits;
	let is_store = l == 0;

	if is_pair {
		out.push(transfer(addr, access_size, rt, is_store, pre_regs, post_regs));
		out.push(transfer(
			addr.wrapping_add(access_size as u64),
			access_size,
			rt2,
			is_store,
			pre_regs,
			post_regs,
		));
		return true;
	}

	out.push(transfer(addr, access_size, rt, is_store, pre_regs, post_regs));
	true
}

fn decode_lse_atomic(
	insn: u32,
	pre_regs: &[u64; KTRACE_REG_COUNT],
	post_regs: Option<&[u64; KTRACE_REG_COUNT]>,
	out: &mut Vec<MemAccess>,
) -> bool {
	if (insn & 0x3fa0_7c00) == 0x08a0_7c00 {
		let size_bits = (insn >> 30) & 3;
		let access_size = 1u8 << size_bits;
		let rs = ((insn >> 16) & 0x1f) as usize;
		let rn = ((insn >> 5) & 0x1f) as usize;
		let rt = (insn & 0x1f) as usize;
		let addr = base_reg(pre_regs, rn);
		let expected = mask_value(gp_reg(pre_regs, rs), access_size);
		let read = transfer(addr, access_size, rs, false, pre_regs, post_regs);
		let success = read.value == Some(expected);
		out.push(read);
		if success {
			out.push(MemAccess {
				kind: AccessKind::Write,
				addr,
				size: access_size,
				value: Some(mask_value(gp_reg(pre_regs, rt), access_size)),
			});
		}
		return true;
	}

	if (insn & 0x3f20_0c00) != 0x3820_0000 {
		return false;
	}
	let size_bits = (insn >> 30) & 3;
	let access_size = 1u8 << size_bits;
	let opc = (insn >> 12) & 0x7;
	let is_swp = (insn & 0x0000_fc00) == 0x0000_8000;
	let rs = ((insn >> 16) & 0x1f) as usize;
	let rn = ((insn >> 5) & 0x1f) as usize;
	let rt = (insn & 0x1f) as usize;
	let addr = base_reg(pre_regs, rn);
	let src_val = mask_value(gp_reg(pre_regs, rs), access_size);

	let read = transfer(addr, access_size, rt, false, pre_regs, post_regs);
	let old_val = read.value;
	if rt != 31 {
		out.push(read);
	}
	let new_val = if is_swp {
		Some(src_val)
	} else {
		old_val.map(|old_val| {
			let computed = match opc {
				0 => old_val.wrapping_add(src_val),
				1 => old_val & !src_val,
				2 => old_val ^ src_val,
				3 => old_val | src_val,
				4 => {
					(sign_extend(old_val, (access_size as u32) * 8)
						.max(sign_extend(src_val, (access_size as u32) * 8))) as u64
				}
				5 => {
					(sign_extend(old_val, (access_size as u32) * 8)
						.min(sign_extend(src_val, (access_size as u32) * 8))) as u64
				}
				6 => old_val.max(src_val),
				7 => old_val.min(src_val),
				_ => src_val,
			};
			mask_value(computed, access_size)
		})
	};

	out.push(MemAccess {
		kind: AccessKind::Write,
		addr,
		size: access_size,
		value: new_val,
	});
	true
}
