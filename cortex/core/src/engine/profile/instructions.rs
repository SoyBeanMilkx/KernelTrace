use super::*;
use crate::engine::index::TRACE_PAGE_SIZE;
use crate::format::{KTRACE_REC_FUNC_RETURN, KTRACE_REC_LOOP_BREAK};

#[derive(Eq, PartialEq, Ord, PartialOrd)]
pub enum InstructionKey {
	Address(u64, u32),
	Mnemonic(String),
}

pub struct InstructionStats {
	pub key: InstructionKey,
	pub hits: u64,
	pub first: (u32, u64),
	pub last: (u32, u64),
}

impl TraceIndex {
	pub fn instruction_profile(
		&self,
		scope: Scope,
		mnemonic: bool,
		cancelled: impl Fn() -> bool,
	) -> Result<Vec<InstructionStats>> {
		let data = self.workspace()?;
		let mut groups = FxHashMap::default();
		if scope.tid.is_some_and(|tid| !data.threads.contains_key(&tid)) || scope.range.is_some() && scope.tid.is_none() {
			return Err(CortexError::InvalidArg("Invalid profile thread".into()));
		}
		for (&tid, t) in &data.threads {
			if scope.tid.is_some_and(|id| id != tid) {
				continue;
			}
			let [start, end] = scope.range.unwrap_or([0, t.count]);
			if start > end || end > t.count {
				return Err(CortexError::InvalidArg("Invalid profile range".into()));
			}
			let size = TRACE_PAGE_SIZE as u64;
			for page in start / size..end.div_ceil(size) {
				if cancelled() || self.cancelled.load(Ordering::Relaxed) {
					return Err(CortexError::InvalidArg("Profile cancelled".into()));
				}
				let rows = t.blocks[page as usize].read(&data.backing, &data.assembly)?;
				let base = page * size;
				for (i, row) in rows.iter().enumerate() {
					let step = base + i as u64;
					if step < start
						|| step >= end
						|| row.insn == 0
						|| row.flags & (KTRACE_REC_FUNC_RETURN | KTRACE_REC_LOOP_BREAK) != 0 {
						continue;
					}
					let key = if mnemonic {
						let name = data.assembly[&row.insn].mnemonic.as_str();
						(
							match name {
								"" | ".word" => "unknown",
								name => name,
							},
							0,
							0,
						)
					} else {
						("", row.pc, row.insn)
					};
					let at = (tid, step);
					let entry = groups.entry(key).or_insert((0, at, at));
					entry.0 += 1;
					entry.2 = at;
				}
			}
		}
		let mut rows: Vec<_> = groups
			.into_iter()
			.map(|((name, pc, insn), (hits, first, last))| {
				let key = if mnemonic {
					InstructionKey::Mnemonic(name.to_owned())
				} else {
					InstructionKey::Address(pc, insn)
				};
				InstructionStats { key, hits, first, last }
			})
			.collect();
		rows.sort_unstable_by(|a, b| b.hits.cmp(&a.hits).then_with(|| a.key.cmp(&b.key)));
		Ok(rows)
	}
}
