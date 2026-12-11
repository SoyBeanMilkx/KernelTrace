use super::flow::{Byte, Frontier, Inputs, Span, Transfer};
use crate::arm64::{Disasm, registers::Effects};
use crate::engine::parsed::ParsedRow;
use crate::format::KTRACE_REG_COUNT;
use smallvec::{SmallVec, smallvec};

pub(super) type Registers = [u64; KTRACE_REG_COUNT];
pub(super) type Flows = SmallVec<[Transfer; 6]>;

fn operands(mut mask: u64, narrow: u64) -> Inputs {
	let mut spans = Inputs::new();
	while mask != 0 {
		let r = mask.trailing_zeros() as u8;
		spans.push(Span::reg(r, if narrow & (1 << r) != 0 { 4 } else { 8 }));
		mask &= mask - 1;
	}
	spans
}

fn zero(out: Span) -> Transfer {
	Transfer::value(Inputs::new(), out, "Constant")
}

pub(super) fn extend(flows: &mut Flows, source: Span, dest: Span, signed: bool) {
	flows.push(Transfer::copy(source, dest.slice(0, source.1)));
	if dest.1 > source.1 {
		let high = dest.slice(source.1, dest.1 - source.1);
		flows.push(if signed {
			Transfer::value(smallvec![source.slice(source.1 - 1, 1)], high, "")
		} else {
			zero(high)
		});
	}
}

fn condition(code: u32, pstate: u64) -> bool {
	let [n, z, c, v] = [31, 30, 29, 28].map(|i| (pstate >> i) & 1 != 0);
	let yes = match code >> 1 {
		0 => z,
		1 => c,
		2 => n,
		3 => v,
		4 => c && !z,
		5 => n == v,
		6 => !z && n == v,
		_ => true,
	};
	if code & 1 != 0 && code < 14 { !yes } else { yes }
}

pub(super) fn transfers(
	row: &ParsedRow,
	op: &Disasm,
	before: &Registers,
	after: &Registers,
	e: Effects,
	live: &Frontier,
	forward: bool,
) -> Result<Flows, &'static str> {
	let word = row.insn;
	let name = op.mnemonic.as_str();
	if (word >> 25) & 15 <= 3 {
		return Err("Unmodeled instruction extension");
	}
	if word & 0x0a00_0000 == 0x0800_0000 {
		if matches!(name, "prfm" | "prfum") {
			return Ok(smallvec![Transfer::sink(operands(e.reads, e.narrow_reads), "Prefetch address")]);
		}
		return super::memory::transfers(row, op, before, after, e, live, forward);
	}
	let mut inputs = operands(e.reads, e.narrow_reads);
	let outputs = operands(e.writes, e.narrow_writes);
	if word & 0x0e00_0000 == 0x0e00_0000 {
		let affected = if forward { &inputs } else { &outputs };
		if affected.iter().any(|&s| live.tracks(s)) {
			return Err("Value crosses an unmodeled SIMD/FP operation");
		}
		return Ok(outputs
			.iter()
			.map(|s| zero(Span(s.0, if matches!(s.0, Byte::Reg(32, _)) { 1 } else { 8 })))
			.collect());
	}
	let mut flows = Flows::new();
	if name == "movk" {
		let rd = (word & 31) as u8;
		if rd != 31 {
			flows.push(zero(Span(Byte::Reg(rd, ((word >> 21) & 3) as u8 * 2), 2)));
			if word >> 31 == 0 {
				flows.push(zero(Span(Byte::Reg(rd, 4), 4)));
			}
		}
		return Ok(flows);
	}
	if word & 0x1f80_0000 == 0x1300_0000 {
		return Ok(super::bits::bitfield(word));
	}
	let branch = matches!(name, "b" | "bl" | "blr" | "br" | "ret" | "cbz" | "cbnz" | "tbz" | "tbnz")
		|| name.starts_with("b.");
	if branch {
		if !inputs.is_empty() {
			flows.push(Transfer::sink(inputs, "Branch"));
		}
		if e.writes & (1 << 30) != 0 {
			flows.push(Transfer::value(Inputs::new(), Span::reg(30, 8), "Return address"));
		}
		return Ok(flows);
	}
	if word & 0x3fe0_0800 == 0x1a80_0000 {
		let cond = (word >> 12) & 15;
		let r = (if condition(cond, before[32]) { word >> 5 } else { word >> 16 } & 31) as u8;
		inputs.clear();
		if cond < 14 {
			inputs.push(Span::reg(32, 1));
		}
		if r != 31 {
			inputs.push(Span::reg(r, if word >> 31 == 0 { 4 } else { 8 }));
		}
	}
	if matches!(name, "ccmp" | "ccmn") && !condition((word >> 12) & 15, before[32]) {
		inputs = smallvec![Span::reg(32, 1)];
	}
	if matches!(name, "sub" | "subs" | "eor")
		&& matches!(word & 0x1f00_0000, 0x0a00_0000 | 0x0b00_0000)
		&& word & 0x00e0_fc00 == 0
		&& ((word >> 5) & 31) == ((word >> 16) & 31)
	{
		inputs.clear();
	}
	if outputs.is_empty() && !inputs.is_empty() {
		flows.push(Transfer::sink(inputs, "Instruction input"));
		return Ok(flows);
	}
	for dest in outputs {
		let logical = word & 0x1f00_0000 == 0x0a00_0000 && word & 0x00c0_fc00 == 0;
		let lanes = (name == "mov" || logical) && !inputs.is_empty() && inputs.iter().all(|s| s.1 == dest.1);
		flows.push(if lanes {
			Transfer::lanes(inputs.clone(), dest)
		} else {
			Transfer::value(
				inputs.clone(),
				dest,
				if name == "mrs" { "System register" } else { "Instruction constant" },
			)
		});
		if let Span(Byte::Reg(r, _), 4) = dest {
			flows.push(zero(Span(Byte::Reg(r, 4), 4)));
		}
	}
	Ok(flows)
}
