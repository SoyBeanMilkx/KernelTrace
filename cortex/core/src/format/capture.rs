use super::{KtrTrailer, read_u32_le, read_u64_le};
use crate::error::{CortexError, Result};
use crate::model::{Accounting, Capture, Integrity, Subset, TrailerMetaInfo};

const STATUS: u32 = 1;
const ACCOUNTING: u32 = 2;
const PARTIAL: u32 = 16;

impl KtrTrailer {
	pub(super) fn parse_meta(&mut self, bytes: &[u8], body: u64) -> Result<()> {
		if self.meta.is_some() || self.capture.subset.is_some() || (bytes.len() != 48 && bytes.len() < 104) {
			return Err(CortexError::InvalidFormat(
				"Invalid or duplicate capture metadata".into(),
			));
		}
		let meta = TrailerMetaInfo {
			cntfrq: read_u64_le(bytes, 0),
			total_steps: read_u64_le(bytes, 8),
			dropped_records: read_u64_le(bytes, 16),
			atomic_skips: read_u64_le(bytes, 24),
			ext_skips: read_u64_le(bytes, 32),
			cfg_flags: read_u32_le(bytes, 40),
		};
		let mut capture = Capture::default();
		let mut partial = meta.dropped_records != 0;
		if bytes.len() >= 104 {
			let flags = read_u32_le(bytes, 100);
			let written = read_u64_le(bytes, 64);
			capture.result_flags = Some(flags);
			capture.written_bytes = Some(written);
			partial |= flags & PARTIAL != 0 || written != body;
			if flags & STATUS != 0 {
				let dropped = read_u64_le(bytes, 48);
				capture.dropped_snap = Some(dropped);
				partial |= dropped != 0;
			}
			if flags & ACCOUNTING != 0 {
				let stats = Accounting {
					produced_bytes: read_u64_le(bytes, 56),
					slot_failures: read_u64_le(bytes, 72),
					record_errors: read_u64_le(bytes, 80),
					loop_breaks: read_u64_le(bytes, 88),
					stop_reason: read_u32_le(bytes, 96),
				};
				partial |= stats.produced_bytes != written
					|| stats.slot_failures != 0
					|| stats.record_errors != 0
					|| stats.loop_breaks != 0
					|| matches!(stats.stop_reason, 4 | 6);
				if flags & STATUS != 0 && matches!(stats.stop_reason, 1 | 2 | 3 | 5) {
					capture.integrity = Integrity::Complete;
				}
				capture.accounting = Some(stats);
			}
		}
		if partial {
			capture.integrity = Integrity::Partial;
		}
		self.meta = Some(meta);
		self.capture = capture;
		Ok(())
	}

	pub(super) fn parse_subset(&mut self, bytes: &[u8]) -> Result<()> {
		if self.meta.is_some() || self.capture.subset.is_some() {
			return Err(CortexError::InvalidFormat("Duplicate subset metadata".into()));
		}
		let subset: Subset =
			serde_json::from_slice(bytes).map_err(|e| CortexError::InvalidFormat(e.to_string()))?;
		self.capture.integrity = if subset.limited || subset.source_integrity == Integrity::Partial {
			Integrity::Partial
		} else {
			Integrity::Unknown
		};
		self.capture.subset = Some(subset);
		Ok(())
	}
}
