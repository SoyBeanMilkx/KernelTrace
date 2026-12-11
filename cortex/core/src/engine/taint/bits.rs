use super::flow::{Byte, Inputs, Span, Transfer};
use super::instruction::Flows;

// UBFM/SBFM/BFM cover immediate shifts, extracts, inserts and sign extensions.
// Describe dependencies at byte granularity, including preserved destination bits.
pub(super) fn bitfield(word: u32) -> Flows {
	let mut flows = Flows::new();
	let rd = (word & 31) as u8;
	if rd == 31 {
		return flows;
	}
	let rn = ((word >> 5) & 31) as u8;
	let width = if word >> 31 == 0 { 32u8 } else { 64 };
	let opc = (word >> 29) & 3;
	let r = ((word >> 16) & 63) as u8;
	let s = ((word >> 10) & 63) as u8;
	let (lsb, first, size) = if r <= s { (0, r, s - r + 1) } else { (width - r, 0, s + 1) };
	for byte in 0..width / 8 {
		let mut sources = Inputs::new();
		let mut preserved = true;
		for bit in byte * 8..byte * 8 + 8 {
			let inside = bit >= lsb && bit < lsb + size;
			let source = if inside {
				Some((rn, (first + bit - lsb) / 8))
			} else if opc == 1 {
				Some((rd, byte))
			} else if opc == 0 && bit >= lsb + size {
				Some((rn, s / 8))
			} else {
				None
			};
			preserved &= !inside && opc == 1;
			if let Some((reg, lane)) = source.filter(|&(reg, _)| reg < 31) {
				let loc = Byte::Reg(reg, lane);
				if !sources.iter().any(|v| v.0 == loc) {
					sources.push(Span(loc, 1));
				}
			}
		}
		if !preserved {
			flows.push(Transfer::value(sources, Span(Byte::Reg(rd, byte), 1), "Zero fill"));
		}
	}
	if width == 32 {
		flows.push(Transfer::value(Inputs::new(), Span(Byte::Reg(rd, 4), 4), "Zero extension"));
	}
	flows
}
