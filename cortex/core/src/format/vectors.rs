use super::{KTRACE_REC_FULL_REGS, KTRACE_REC_VEC_HI};
use crate::error::{CortexError, Result};
use std::sync::Arc;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct VectorState {
	pub valid: u32,
	pub words: [[u64; 2]; 32],
}

impl VectorState {
	pub fn values(&self) -> impl Iterator<Item = Option<String>> + '_ {
		self.words.iter().enumerate().map(|(i, [lo, hi])| {
			(self.valid & (1 << i) != 0).then(|| format!("0x{hi:016x}{lo:016x}"))
		})
	}
}

#[derive(Default, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct Banks {
	seen: u8,
	full: bool,
}

impl Banks {
	pub fn accept(&mut self, flags: u16) -> bool {
		let bit = if flags & KTRACE_REC_VEC_HI != 0 { 2 } else { 1 };
		let full = flags & KTRACE_REC_FULL_REGS != 0;
		if self.seen & bit != 0 || self.seen != 0 && full != self.full {
			return false;
		}
		self.seen |= bit;
		self.full = full;
		true
	}
}

#[derive(Default)]
pub struct Tracker {
	pub state: Option<Arc<VectorState>>,
	parent: Option<(u64, u64, u32)>,
	banks: Banks,
}

impl Tracker {
	pub fn begin(&mut self, key: (u64, u64, u32), flags: u16) {
		if self.state.is_some() && (flags & (super::DISCONTINUITY | KTRACE_REC_FULL_REGS) != 0
			|| self.parent.is_some_and(|prev| prev.2 != key.2)) {
			self.state = Some(Arc::default());
		}
		self.parent = Some(key);
		self.banks = Banks::default();
	}

	pub fn apply(&mut self, key: (u64, u64, u32), flags: u16, valid: u32, mask: u64, words: &[u64]) -> Result<()> {
		let bank = usize::from(flags & KTRACE_REC_VEC_HI != 0);
		let full = flags & KTRACE_REC_FULL_REGS != 0;
		let first = self.banks.seen == 0;
		if self.parent != Some(key) || mask > u32::MAX as u64 || valid > u16::MAX as u32
			|| words.len() != mask.count_ones() as usize || !self.banks.accept(flags) {
			return Err(CortexError::InvalidFormat(format!("Invalid Q/V bank at tick {}, pc {:#x}", key.0, key.1)));
		}
		if full && first && self.state.as_ref().is_some_and(|v| v.valid != 0) {
			self.state = None;
		}
		let state = Arc::make_mut(self.state.get_or_insert_with(Arc::default));
		let mut payload = words.iter();
		for i in 0..16 {
			let index = bank * 16 + i;
			let bit = 1 << index;
			let parts = (mask >> (2 * i)) & 3;
			let known = valid & (1 << i) != 0 && (full || state.valid & bit != 0 || parts == 3);
			for half in 0..2 {
				if parts & (1 << half) != 0 {
					state.words[index][half] = *payload.next().unwrap();
				}
			}
			if known {
				state.valid |= bit;
			} else {
				state.valid &= !bit;
				state.words[index] = [0; 2];
			}
		}
		Ok(())
	}
}
