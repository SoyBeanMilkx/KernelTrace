use super::flow::{Byte, Frontier, Inputs, Span, Transfer};
use super::instruction::{Flows, Registers, extend};
use crate::arm64::{
	Disasm,
	flow::sign_extend,
	mem::{pair_address, single_address},
	registers::Effects,
};
use crate::engine::parsed::ParsedRow;
use smallvec::smallvec;

pub(super) fn transfers(
	row: &ParsedRow,
	op: &Disasm,
	before: &Registers,
	e: Effects,
	live: &Frontier,
	forward: bool,
) -> Result<Flows, &'static str> {
	let word = row.insn;
	let pair = word & 0x3a00_0000 == 0x2800_0000;
	let single = word & 0x3a00_0000 == 0x3800_0000;
	let literal = word & 0x3b00_0000 == 0x1800_0000;
	if !(pair || single || literal) || word & 0x3f20_0c00 == 0x3820_0000 {
		return Err("Unmodeled vector, atomic or special memory access");
	}
	let mut flows = Flows::new();
	let base = ((word >> 5) & 31) as u8;
	if !literal {
		let mut address = smallvec![Span::reg(base, 8)];
		if single && word & 0x0120_0c00 == 0x0020_0800 {
			let index = ((word >> 16) & 31) as u8;
			if index < 31 {
				address.push(Span::reg(index, if word & (1 << 13) != 0 { 8 } else { 4 }));
			}
		}
		flows.push(Transfer::sink(address, "Access address"));
		let writeback =
			if pair { word & (1 << 23) != 0 } else { single && word & 0x0120_0400 == 0x0000_0400 };
		if writeback {
			flows.push(Transfer::value(smallvec![Span::reg(base, 8)], Span::reg(base, 8), ""));
		}
	}
	if word & (1 << 26) != 0 {
		let opc = word >> 30;
		let (address, size, load) = if pair && opc < 3 {
			(pair_address(word, before, opc + 2), 2 << (opc + 2), (word >> 22) & 1 != 0)
		} else if single {
			let scale = if word & (1 << 23) != 0 { 4 } else { opc };
			(
				single_address(word, before, scale).ok_or("Vector access address unavailable")?,
				1 << scale,
				(word >> 22) & 1 != 0,
			)
		} else if literal && opc < 3 {
			let offset = sign_extend(u64::from((word >> 5) & 0x7ffff), 19) << 2;
			(row.pc.wrapping_add_signed(offset), 4 << opc, true)
		} else {
			return Err("Unmodeled vector memory access");
		};
		let bytes = Span(Byte::Mem(address), size);
		if forward == load && live.tracks(bytes) {
			return Err("Tracked bytes cross a SIMD memory transfer");
		}
		if !load {
			flows.push(Transfer::value(Inputs::new(), bytes, "Vector register"));
		}
		return Ok(flows);
	}

	let count = if pair { 2 } else { 1 };
	let accesses = &row.mem[row.mem.partition_point(|m| m.kind == crate::model::AccessKind::Snapshot)..];
	if accesses.len() != count || accesses.iter().any(|m| m.value.is_none()) {
		return Err("Instruction memory access unavailable");
	}
	for (i, access) in accesses.iter().enumerate() {
		let reg = (if i == 0 { word } else { word >> 10 } & 31) as u8;
		let bytes = Span(Byte::Mem(access.addr), access.size);
		if access.size == 0 || access.size > 8 {
			return Err("Unsupported memory access width");
		}
		if access.is_write() {
			flows.push(if reg == 31 {
				Transfer::value(Inputs::new(), bytes, "Zero register")
			} else {
				Transfer::copy(Span::reg(reg, access.size), bytes)
			});
		} else if reg != 31 {
			let dest = Span::reg(reg, if e.narrow_writes & (1 << reg) == 0 { 8 } else { 4 });
			if dest.1 < bytes.1 {
				return Err("Unsupported load width");
			}
			extend(
				&mut flows,
				bytes,
				dest,
				["sb", "sh", "sw"].iter().any(|suffix| op.mnemonic.ends_with(suffix)),
			);
			if dest.1 == 4 {
				flows.push(Transfer::value(Inputs::new(), Span(Byte::Reg(reg, 4), 4), "Zero extension"));
			}
		} else {
			flows.push(Transfer::sink(smallvec![bytes], "Discarded load"));
		}
	}
	Ok(flows)
}
