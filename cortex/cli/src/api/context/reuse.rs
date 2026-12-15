use super::*;
use std::time::Instant;

impl Context {
	pub fn prefer_archive(&self) {
		if self.is_ktr() {
			let plain = self.so.is_empty() && self.symbol_map.is_none();
			self.reuse.set(if plain { "pending" } else { "attachments" });
		}
	}

	pub fn build_times(&self) -> Option<cortex_core::engine::index::BuildTimes> {
		self.reader.get()?.build_times()
	}

	pub fn backend(&self) -> &'static str {
		if !self.built.get() {
			"unloaded"
		} else if self.cached_atr.get().is_some() || self.reader.get().is_some_and(|r| r.ktr().is_none()) {
			"atr"
		} else {
			"ktr"
		}
	}

	pub(super) fn prepare(&self, index: &TraceIndex) -> Result<()> {
		let started = Instant::now();
		let result = cancel::watch_load(index, self.deadline.get(), self.progress.borrow().as_ref());
		self.load_time.set(self.load_time.get() + started.elapsed());
		result
	}

	pub(super) fn try_archive(&self) -> Result<bool> {
		let path = self.path.with_extension("atr");
		let Ok(stamp) = Stamp::read(&path) else {
			self.reuse.set("missing");
			return Ok(false);
		};
		let index = match TraceIndex::open_cached_atr(&path, self.ktr()?) {
			Ok(Some(index)) => index,
			Ok(None) => {
				self.reuse.set("unverified");
				return Ok(false);
			}
			Err(_) => {
				self.reuse.set("invalid");
				return Ok(false);
			}
		};
		if let Err(e) = self.prepare(&index) {
			if matches!(e.code, "CANCELLED" | "TIMEOUT") {
				return Err(e);
			}
			self.reuse.set("invalid");
			return Ok(false);
		}
		if Stamp::read(&path)? != stamp {
			return Err(error("SOURCE_CHANGED", "Archive changed during loading"));
		}
		self.cached_atr.get_or_init(|| (stamp, index));
		self.reuse.set("hit");
		Ok(true)
	}
}
