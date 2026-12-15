use super::flow::sign_extend;

pub struct Decision {
	pub target: u64,
	pub taken: bool,
	pub test: String,
	pub source: Option<u8>,
}

pub fn conditional_target(pc: u64, insn: u32) -> Option<u64> {
	let bits = match insn & 0x7e00_0000 {
		0x3600_0000 => 14,
		0x3400_0000 => 19,
		_ if insn >> 24 == 0x54 => 19,
		_ => return None,
	};
	let delta = sign_extend(u64::from(insn >> 5) & ((1 << bits) - 1), bits);
	Some(pc.wrapping_add_signed(delta * 4))
}

pub fn decision(pc: u64, insn: u32, regs: &[u64]) -> Option<Decision> {
	let target = conditional_target(pc, insn)?;
	if insn >> 24 == 0x54 {
		let flags = regs.get(32)? >> 28 & 15;
		let (n, z, c, v) = (flags & 8 != 0, flags & 4 != 0, flags & 2 != 0, flags & 1 != 0);
		let (taken, predicate) = match insn & 15 {
			0 => (z, "EQ · Z = 1"),
			1 => (!z, "NE · Z = 0"),
			2 => (c, "CS · C = 1"),
			3 => (!c, "CC · C = 0"),
			4 => (n, "MI · N = 1"),
			5 => (!n, "PL · N = 0"),
			6 => (v, "VS · V = 1"),
			7 => (!v, "VC · V = 0"),
			8 => (c && !z, "HI · C = 1 and Z = 0"),
			9 => (!c || z, "LS · C = 0 or Z = 1"),
			10 => (n == v, "GE · N = V"),
			11 => (n != v, "LT · N ≠ V"),
			12 => (!z && n == v, "GT · Z = 0 and N = V"),
			13 => (z || n != v, "LE · Z = 1 or N ≠ V"),
			14 => (true, "AL · always"),
			_ => (true, "NV · always"),
		};
		let source = (insn & 15 < 14).then_some(32);
		let test = if source.is_some() { format!("{predicate} · NZCV {flags:04b}") } else { predicate.into() };
		return Some(Decision { target, taken, test, source });
	}
	let rt = (insn & 31) as u8;
	let source = (rt != 31).then_some(rt);
	let wide = insn >> 31 != 0;
	let value = if rt == 31 { 0 } else { *regs.get(rt as usize)? };
	let value = if wide { value } else { value & 0xffff_ffff };
	let reg = if wide { 'X' } else { 'W' };
	let name = if rt == 31 { "ZR".into() } else { rt.to_string() };
	let mut test = format!("{reg}{name}={value:#x}");
	let tested = if insn & 0x0200_0000 != 0 {
		let bit = ((insn >> 31) << 5) | ((insn >> 19) & 31);
		let flag = value >> bit & 1;
		test.push_str(&format!(" · bit {bit}={flag}"));
		flag
	} else {
		value
	};
	let nonzero = insn & 0x0100_0000 != 0;
	test.push_str(if nonzero { " · test ≠ 0" } else { " · test = 0" });
	Some(Decision { target, taken: (tested != 0) == nonzero, test, source })
}
