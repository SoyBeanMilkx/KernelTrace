#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowKind {
	Normal,
	CallDirect(u64),
	CallIndirect(u8),
	BranchDirect(u64),
	BranchIndirect(u8),
	Return,
	Svc(u16),
}

pub fn classify_flow(pc: u64, insn: u32) -> FlowKind {
	if (insn & 0xffe0_001f) == 0xd400_0001 {
		let imm16 = ((insn >> 5) & 0xffff) as u16;
		return FlowKind::Svc(imm16);
	}

	if (insn & 0xfc00_0000) == 0x9400_0000 {
		if insn == 0x9400_0000 || insn == 0x9400_0001 {
			return FlowKind::Normal;
		}
		let imm26 = sign_extend((insn & 0x03ff_ffff) as u64, 26);
		let target = pc.wrapping_add((imm26 << 2) as u64);
		return FlowKind::CallDirect(target);
	}

	if (insn & 0xffff_fc1f) == 0xd63f_0000 {
		let rn = ((insn >> 5) & 0x1f) as u8;
		return FlowKind::CallIndirect(rn);
	}
	if (insn & 0xffff_f81f) == 0xd63f_081f || (insn & 0xffff_f800) == 0xd73f_0800 {
		let rn = ((insn >> 5) & 0x1f) as u8;
		return FlowKind::CallIndirect(rn);
	}

	if (insn & 0xfc00_0000) == 0x1400_0000 {
		let imm26 = sign_extend((insn & 0x03ff_ffff) as u64, 26);
		let target = pc.wrapping_add((imm26 << 2) as u64);
		return FlowKind::BranchDirect(target);
	}

	if (insn & 0xffff_fc1f) == 0xd61f_0000
		|| (insn & 0xffff_f81f) == 0xd61f_081f
		|| (insn & 0xffff_f800) == 0xd71f_0800
	{
		let rn = ((insn >> 5) & 0x1f) as u8;
		return FlowKind::BranchIndirect(rn);
	}

	if (insn & 0xffff_fc1f) == 0xd65f_0000 || insn == 0xd65f_0bff || insn == 0xd65f_0fff {
		return FlowKind::Return;
	}

	FlowKind::Normal
}

pub fn sign_extend(val: u64, bits: u32) -> i64 {
	let shift = 64 - bits;
	((val << shift) as i64) >> shift
}
