use super::{KtrTrailer, read_u32_le, read_u64_le};
use crate::error::{CortexError, Result};
use crate::model::{Accounting, Capture, Integrity, Subset, TrailerMetaInfo};

const STATUS: u32 = 1;
const ACCOUNTING: u32 = 2;
const PARTIAL: u32 = 16;
const SNAP_READ_ERROR: u32 = 1 << 5;
const SNAP_READ_STATS: u32 = 1 << 6;
const VEC_MISSING: u32 = 1 << 7;
const VEC_STATS: u32 = 1 << 8;
const NO_VEC: u32 = 1 << 8;

impl crate::model::TraceSessionInfo {
	pub fn vector_coverage(&self) -> &'static str {
		let cfg = self.meta.as_ref().map(|m| m.cfg_flags)
			.or_else(|| self.capture.subset.as_ref()?.cfg_flags);
		if self.capture.result_flags.unwrap_or(0) & VEC_MISSING != 0 || self.capture.vec_missing.unwrap_or(0) > 0 {
			"partial"
		} else if cfg.is_some_and(|flags| flags & NO_VEC != 0) {
			"disabled"
		} else if self.capture.vec_missing == Some(0) && self.capture.integrity == Integrity::Complete
			&& self.meta.as_ref().is_some_and(|m| m.total_steps != 0) {
			"no_reported_gaps"
		} else {
			"unknown"
		}
	}
}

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
			if flags & VEC_STATS != 0 {
				if bytes.len() < 112 {
					return Err(CortexError::InvalidFormat("Truncated Q/V statistics".into()));
				}
				capture.vec_missing = Some(read_u64_le(bytes, 104));
			}
			partial |= flags & VEC_MISSING != 0 || capture.vec_missing.unwrap_or(0) != 0;
			if flags & (SNAP_READ_ERROR | SNAP_READ_STATS) != 0 {
				capture.snap_read_errors = Some(read_u32_le(bytes, 44));
			}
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
