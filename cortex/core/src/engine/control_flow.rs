use super::index::{TRACE_PAGE_SIZE, TraceIndex};
use crate::error::{CortexError, Result};
use crate::format::{
	KTRACE_REC_ATOMIC_SKIP, KTRACE_REC_CALL_RETURN, KTRACE_REC_EXT_RETURN, KTRACE_REC_FULL_REGS,
	KTRACE_REC_FUNC_RETURN, KTRACE_REC_LOOP_BREAK,
};
use rustc_hash::FxHashMap;
use serde::Serialize;
use std::sync::atomic::Ordering;

#[derive(Serialize)]
struct Site {
	pc: String,
	insn: u32,
	mnemonic: String,
	first: u64,
	last: u64,
	hits: u64,
}

#[derive(Default, Serialize)]
pub struct Observations {
	sites: Vec<Site>,
	edges: Vec<(usize, usize, bool, u64, u64, u64, u64)>,
}

impl TraceIndex {
	pub fn control_flow(
		&self,
		tid: u32,
		call_id: u32,
		cancelled: impl Fn() -> bool,
	) -> Result<Observations> {
		let data = self.workspace()?;
		let call = data
			.calls
			.node(tid, call_id)
			.ok_or_else(|| CortexError::InvalidArg("Unknown function invocation".into()))?;
		let thread = data.threads.get(&tid)
			.filter(|t| call.start_step <= call.end_step && call.end_step < t.count)
			.ok_or_else(|| CortexError::InvalidFormat("invalid function invocation range".into()))?;
		let mut sites = Vec::<Site>::new();
		let mut addresses = FxHashMap::default();
		let mut counts = FxHashMap::default();
		let mut previous = None;
		let lost = self
			.session_info()
			.meta
			.as_ref()
			.is_some_and(|m| m.dropped_records != 0);
		let children = &data.calls.nodes(tid)[call_id as usize + 1..];
		let mut children = children
			.iter()
			.take_while(|n| n.depth > call.depth && n.start_step <= call.end_step)
			.filter(|n| n.parent_id == Some(call_id) && n.end_step > n.start_step)
			.peekable();
		let page_size = TRACE_PAGE_SIZE as u64;
		let mut page = call.start_step / page_size;
		while page <= call.end_step / page_size && call.self_steps > 0 {
			if self.cancelled.load(Ordering::Relaxed) || cancelled() {
				return Err(CortexError::InvalidArg(
					"Control flow analysis cancelled".into(),
				));
			}
			let base = page * page_size;
			while children.next_if(|n| n.end_step < base).is_some() {}
			if let Some(child) = children.peek()
				&& child.start_step < base
				&& child.end_step >= base + page_size - 1
			{
				if child.end_step >= call.end_step {
					break;
				}
				page = (child.end_step + 1) / page_size;
				continue;
			}
			let rows = thread.blocks[page as usize].read(&data.backing, &data.assembly)?;
			for (i, row) in rows.iter().enumerate() {
				let step = base + i as u64;
				if step < call.start_step || step > call.end_step || row.call != call_id {
					continue;
				}
				if row.flags & (KTRACE_REC_FUNC_RETURN | KTRACE_REC_LOOP_BREAK) != 0 {
					previous = None;
					continue;
				}
				let id = *addresses.entry((row.pc, row.insn)).or_insert_with(|| {
					sites.push(Site {
						pc: format!("{:#x}", row.pc),
						insn: row.insn,
						mnemonic: data.assembly[&row.insn].mnemonic.clone(),
						first: step,
						last: step,
						hits: 0,
					});
					sites.len() - 1
				});
				sites[id].hits += 1;
				sites[id].last = step;
				let gap = row.flags & KTRACE_REC_ATOMIC_SKIP != 0
					|| lost && row.flags & KTRACE_REC_FULL_REGS != 0;
				if let Some((from, last, time)) = previous
					&& !gap
				{
					let resumed = step != last + 1
						|| row.flags & (KTRACE_REC_CALL_RETURN | KTRACE_REC_EXT_RETURN) != 0;
					let (hits, ticks, timed, _) = counts
						.entry((from, id, resumed))
						.or_insert((0u64, 0u64, 0u64, last));
					*hits += 1;
					if !resumed && let Some(delta) = row.timestamp.checked_sub(time) {
						*ticks += delta;
						*timed += 1;
					}
				}
				previous = Some((id, step, row.timestamp));
			}
			page += 1;
		}
		let mut edges: Vec<_> = counts
			.into_iter()
			.map(|((a, b, resumed), (n, ticks, timed, step))| (a, b, resumed, n, ticks, timed, step))
			.collect();
		edges.sort_unstable();
		Ok(Observations { sites, edges })
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::KtrFile;
	use crate::format::{KTRACE_REG_COUNT, KtrHeader, KtrTrailer, RawRecord, writer::KtrWriter};
	use crate::model::VaRange;

	#[test]
	fn invocation_ownership_gaps_and_return_frames_survive_archive() {
		let temp = tempfile::tempdir().unwrap();
		let path = temp.path().join("flow.ktr");
		let header = KtrHeader {
			magic: crate::format::KTRACE_FILE_MAGIC,
			version: 2,
			target_pid: 1,
			module_base: 0x1000,
			entry_pc: 0x1000,
			module_name: "sample.so".into(),
			ranges: vec![VaRange {
				start: 0x1000,
				end: 0x1800,
			}],
		};
		let mut writer = KtrWriter::create(&path, &header).unwrap();
		let mut step = 0;
		let mut emit = |pc, insn, flags| {
			let first = step == 0;
			writer
				.write_record(&RawRecord {
					timestamp: step * 10,
					pc,
					insn,
					flags,
					tid: 1,
					invocation_id: 7,
					cpu: 0,
					reg_vals: [0; KTRACE_REG_COUNT],
					reg_mask: if first {
						(1 << KTRACE_REG_COUNT) - 1
					} else {
						0
					},
					reg_count: if first { KTRACE_REG_COUNT as u8 } else { 0 },
				})
				.unwrap();
			step += 1;
		};
		emit(0x1000, 0xd503201f, KTRACE_REC_FULL_REGS);
		emit(0x1004, 0x9400003f, 0);
		for _ in 0..2048 {
			emit(0x1100, 0x14000000, 0);
		}
		emit(0x1104, 0xd65f03c0, 0);
		emit(0x1008, 0xd503201f, 0);
		emit(0x100c, 0xd65f03c0, KTRACE_REC_ATOMIC_SKIP);
		emit(0x1800, 0xd503201f, KTRACE_REC_FUNC_RETURN);
		writer.finish_with_trailer(&KtrTrailer::default()).unwrap();
		let index = TraceIndex::new(KtrFile::open(&path).unwrap());
		index.build_in(temp.path());
		let atr = temp.path().join("flow.atr");
		index.save_atr(&atr).unwrap();
		let restored = TraceIndex::open_atr(&atr).unwrap();
		restored.build_in(temp.path());
		for index in [&index, &restored] {
			let root = index.control_flow(1, 0, || false).unwrap();
			assert_eq!(
				root.sites.iter().map(|s| s.first).collect::<Vec<_>>(),
				[0, 1, 2051, 2052]
			);
			assert_eq!(root.edges, [(0, 1, false, 1, 10, 1, 0), (1, 2, true, 1, 0, 0, 1)]);
			let child = index.control_flow(1, 1, || false).unwrap();
			assert_eq!(
				(
					child.sites[0].hits,
					child.sites[0].first,
					child.sites[0].last
				),
				(2048, 2, 2049)
			);
			assert_eq!(child.edges[0], (0, 0, false, 2047, 20470, 2047, 2));
			assert!(index.control_flow(1, 1, || true).is_err());
			assert!(index.control_flow(2, 0, || false).is_err());
		}
	}
}
