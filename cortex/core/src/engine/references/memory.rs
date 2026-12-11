use super::{Access, AccessDetail, BLOCK_BUDGET, PAGE_HITS, Page, Workspace, hit};
use crate::arm64::mem::decode_mem_accesses;
use crate::engine::index::TRACE_PAGE_SIZE;
use crate::error::Result;
use crate::format::KTRACE_REG_COUNT;
use std::collections::BTreeSet;

pub(super) fn search(
	data: &Workspace,
	tid: u32,
	start: u64,
	last: u64,
	access: Access,
	cursor: u64,
) -> Result<Page> {
	let thread = &data.threads[&tid];
	let mut page = Page::default();
	if cursor >= thread.count {
		return Ok(page);
	}
	let first_block = cursor as usize / TRACE_PAGE_SIZE;
	let first_key = start >> 4;
	let last_key = last >> 4;
	let mut candidates = BTreeSet::new();
	let mut collect = |key: u64, blocks: &[(usize, u16)]| {
		let low = if key == first_key { start & 15 } else { 0 };
		let high = if key == last_key { last & 15 } else { 15 };
		let mask = (u16::MAX << low) & (u16::MAX >> (15 - high));
		let pos = blocks.partition_point(|&(block, _)| block < first_block);
		for &(block, touched) in &blocks[pos..] {
			if candidates.len() > BLOCK_BUDGET && candidates.last().is_some_and(|&end| block >= end) {
				break;
			}
			if touched & mask == 0 {
				continue;
			}
			candidates.insert(block);
			if candidates.len() > BLOCK_BUDGET + 1 {
				candidates.pop_last();
			}
		}
	};
	if last_key - first_key < thread.memory.len() as u64 {
		for key in first_key..=last_key {
			if let Some(blocks) = thread.memory.get(&key) {
				collect(key, blocks);
			}
		}
	} else {
		for (&key, blocks) in &thread.memory {
			if (first_key..=last_key).contains(&key) {
				collect(key, blocks);
			}
		}
	}
	for (i, block) in candidates.into_iter().enumerate() {
		let base = (block * TRACE_PAGE_SIZE) as u64;
		if i == BLOCK_BUDGET {
			page.next = Some(base);
			break;
		}
		let mut regs = [0; KTRACE_REG_COUNT];
		for (index, row) in thread.blocks[block].read(&data.backing, &data.assembly)?.into_iter().enumerate()
		{
			if let Some(reset) = &row.reset {
				regs.copy_from_slice(reset);
			}
			let before = regs;
			for &(r, value) in &row.changes {
				regs[r as usize] = value;
			}
			let step = base + index as u64;
			if step < cursor {
				continue;
			}
			if page.hits.len() >= PAGE_HITS {
				page.next = Some(step);
				return Ok(page);
			}
			let overlaps = |m: &crate::model::MemAccess| {
				m.size != 0 && m.addr <= last && m.addr.saturating_add(u64::from(m.size) - 1) >= start
			};
			if !row.mem.iter().any(overlaps) {
				continue;
			}
			let executed = decode_mem_accesses(row.pc, row.insn, &before, Some(&regs)).len();
			let snapshots = row.mem.len().saturating_sub(executed);
			for (j, m) in row.mem.iter().enumerate().filter(|(_, m)| overlaps(m)) {
				let (category, label) = if j < snapshots {
					(Access::Snapshot, "Snapshot")
				} else if m.is_write {
					(Access::Write, "Write")
				} else {
					(Access::Read, "Read")
				};
				if access != Access::All && access != category {
					continue;
				}
				let mut entry = hit(data, tid, step, &row, label);
				entry.access = Some(AccessDetail {
					address: format!("{:#x}", m.addr),
					size: m.size,
					value: format!("{:#x}", m.value),
				});
				page.hits.push(entry);
			}
		}
	}
	Ok(page)
}
