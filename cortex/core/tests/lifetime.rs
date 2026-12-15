use cortex_core::KtrFile;
use cortex_core::engine::index::{TRACE_PAGE_SIZE, TraceIndex};
use cortex_core::engine::inspection::{FileOrigin, Target};
use cortex_core::engine::memory::address;
use cortex_core::format::ksym::{KsymTable, SymbolEntry};
use cortex_core::format::maps::ProcMaps;
use cortex_core::format::{KTRACE_FILE_MAGIC, KTRACE_HEADER_SIZE, KTRACE_REC_MEM_SNAP, REC_GAP};
use std::io::Write;

#[derive(Default)]
struct Sample {
	data: Vec<u8>,
	symbols: Vec<SymbolEntry>,
	count: u64,
}

impl Sample {
	fn row(&mut self, insn: u32, flags: u16, regs: &[u64]) -> u64 {
		self.row_at(0x10000 + 4 * self.count, insn, flags, regs)
	}

	fn row_at(&mut self, pc: u64, insn: u32, flags: u16, regs: &[u64]) -> u64 {
		let step = self.count;
		self.count += 1;
		for word in [step, pc, (1 << regs.len()) - 1, 1 | (u64::from(insn) << 32), u64::from(flags) << 16] {
			self.data.extend(word.to_le_bytes());
		}
		for value in regs {
			self.data.extend(value.to_le_bytes());
		}
		step
	}

	fn call_site(&mut self, name: &str, args: &[u64]) {
		let offset = self.symbols.len() as u32 * 4;
		self.symbols.push(SymbolEntry { offset, size: 4, name: name.into() });
		let mut regs = [0; 10];
		regs[..args.len()].copy_from_slice(args);
		regs[9] = 0x8000 + u64::from(offset);
		self.row(0xd63f0120, 0, &regs);
	}

	fn call(&mut self, name: &str, args: &[u64], ret: u64) -> u64 {
		self.call_site(name, args);
		self.row(0xd503201f, 0, &[ret])
	}

	fn svc(&mut self, nr: u64, args: &[u64], ret: u64) -> u64 {
		let mut regs = [0; 9];
		regs[..args.len()].copy_from_slice(args);
		regs[8] = nr;
		let site = self.row(0xd4000001, 0, &regs);
		self.row(0xd503201f, 0, &[ret]);
		site
	}

	fn store(&mut self, address: u64, word: u64) -> u64 {
		self.row(0xf9000020, 0, &[word, address])
	}

	fn index(self) -> TraceIndex {
		let mut file = tempfile::NamedTempFile::new().unwrap();
		let mut header = [0; KTRACE_HEADER_SIZE];
		header[..4].copy_from_slice(&KTRACE_FILE_MAGIC.to_le_bytes());
		header[4] = 1;
		header[16..24].copy_from_slice(&0x10000u64.to_le_bytes());
		header[24..32].copy_from_slice(&0x10000u64.to_le_bytes());
		file.write_all(&header).unwrap();
		file.write_all(&self.data).unwrap();
		let mut input = KtrFile::open(file.path()).unwrap();
		input.trailer.maps = ProcMaps::parse("8000-9000 r-xp 00000000 00:00 0 /lib/libc.so\n");
		input.trailer.symbols.insert(KsymTable::from_entries("libc.so".into(), self.symbols));
		let index = TraceIndex::new(input);
		index.prepare().unwrap();
		index
	}
}

fn byte(index: &TraceIndex, step: u64, address: u64) -> (Option<u8>, Option<&'static str>) {
	let cells = index.memory(1, step, address, 1).unwrap();
	let cell = cells.first().expect("expected a memory observation or boundary");
	(cell.current_value(), cell.reason())
}

#[test]
fn heap_reuse_and_resize() {
	let mut sample = Sample::default();
	let p = 0xb400_0000_0000_4000;
	sample.call("malloc", &[8], p);
	sample.store(p, 0x8877665544332211);
	let failed = sample.call("realloc", &[p, 32], 0);
	let shrink = sample.call("realloc", &[p, 4], p);
	let grow = sample.call("realloc", &[p, 16], p);
	let moved = sample.call("realloc", &[p, 20], 0x5000);
	let free = sample.call("free", &[0x5000], 0);
	let reuse = sample.call("malloc", &[4], 0x4000);
	let zero = sample.call("calloc", &[2, 4], 0x5000);
	let index = sample.index();
	assert_eq!(byte(&index, failed, p + 7), (Some(0x88), None));
	assert_eq!(byte(&index, shrink, p + 4), (None, Some("resized")));
	let cells = index.memory(1, shrink, p + 4, 1).unwrap();
	assert_eq!(cells[0].evidence(), "lifetime");
	assert_eq!(cells[0].validity(), "boundary");
	assert_eq!(cells[0].reported_confidence(), cortex_core::model::Confidence::Unknown);
	assert_eq!(byte(&index, grow, p + 7), (None, Some("resized")));
	assert_eq!(byte(&index, moved, p), (None, Some("freed")));
	assert_eq!(byte(&index, moved, 0x5003), (Some(0x44), None));
	assert_eq!(byte(&index, moved, 0x5004), (None, Some("new_allocation")));
	assert_eq!(byte(&index, free, 0x5003), (None, Some("freed")));
	assert_eq!(byte(&index, reuse, p), (None, Some("new_allocation")));
	assert_eq!(byte(&index, zero, 0x5007), (Some(0), None));
}

#[test]
fn mapping_changes_take_effect_at_return() {
	let mut sample = Sample::default();
	let p = 0x4000;
	let anon = sample.call("mmap", &[0, 8192, 3, 0x22], p);
	sample.store(p, 0x1234);
	let failed = sample.svc(222, &[p, 4096, 1, 2], (-12i64) as u64) + 1;
	let file = sample.svc(222, &[p, 4096, 1, 2], p) + 1;
	let write = sample.store(p, 0x78);
	let unmap = sample.call("munmap", &[p, 4096], 0);
	let index = sample.index();
	assert_eq!(byte(&index, anon, p), (Some(0), None));
	assert_eq!(byte(&index, failed, p), (Some(0x34), None));
	assert_eq!(byte(&index, file - 1, p), (Some(0x34), None));
	assert_eq!(byte(&index, file, p), (None, Some("file_mapping")));
	assert_eq!(byte(&index, write, p), (Some(0x78), None));
	assert_eq!(byte(&index, unmap, p), (None, Some("unmapped")));
	assert_eq!(byte(&index, unmap, p + 4096), (Some(0), None));
}

fn file(index: &TraceIndex, step: u64) -> Option<FileOrigin> {
	let inspection = index.inspect(1, Target::Svc(step), 0).unwrap();
	inspection.arguments.into_iter().find(|v| v.name == "fd").unwrap().value.file
}

#[test]
fn fd_identity_survives_dup_and_archive_but_not_reuse_or_gaps() {
	let mut sample = Sample::default();
	let path = 0x4000;
	sample.store(path, 0x6161);
	while sample.count < TRACE_PAGE_SIZE as u64 - 1 {
		sample.row(0xd503201f, 0, &[]);
	}
	let first = sample.svc(56, &[0, path], 0);
	sample.call("dup", &[0], 7);
	sample.svc(57, &[0], 0);
	sample.store(path, 0x6262);
	let second = sample.call("open", &[path], 0) - 1;
	let mapping = sample.svc(222, &[0, 4096, 1, 2, 7], 0x8000);
	let ignored = sample.svc(222, &[0, 4096, 1, 0x22, 7], 0x9000);
	let reused = sample.svc(63, &[0], 0);
	sample.svc(57, &[7], u64::MAX);
	let live = sample.svc(63, &[7], 0);
	sample.svc(57, &[7], 0);
	let closed = sample.svc(63, &[7], 0);
	sample.row(0xd503201f, REC_GAP, &[]);
	let gap = sample.svc(63, &[0], 0);
	let index = sample.index();
	let dir = tempfile::tempdir().unwrap();
	let archive = dir.path().join("resources.atr");
	index.save_atr(&archive).unwrap();
	let reopened = TraceIndex::open_atr(&archive).unwrap();
	reopened.prepare().unwrap();
	for trace in [&index, &reopened] {
		let a = file(trace, mapping).unwrap();
		assert_eq!(a.step, first);
		assert_eq!(a.path.as_deref(), Some("\"aa\""));
		assert!(file(trace, ignored).is_none());
		let b = file(trace, reused).unwrap();
		assert_eq!(b.step, second);
		assert_eq!(b.path.as_deref(), Some("\"bb\""));
		assert_eq!(file(trace, live).unwrap().step, first);
		assert!(file(trace, closed).is_none());
		assert!(file(trace, gap).is_none());
	}
}

#[test]
fn mapping_observations_and_copy_do_not_revive_old_bytes() {
	let mut sample = Sample::default();
	let p = 0x4000;
	sample.store(p, 0x7788);
	let mapped = sample.svc(222, &[p, 4096, 1, 2], p) + 1;
	sample.data.extend(mapped.to_le_bytes());
	sample.data.extend(p.to_le_bytes());
	sample.data.extend(1u64.to_le_bytes());
	sample.data.extend(1u32.to_le_bytes());
	sample.data.extend(1u32.to_le_bytes());
	sample.data.extend((u64::from(KTRACE_REC_MEM_SNAP) << 16).to_le_bytes());
	sample.data.extend(0x22u64.to_le_bytes());
	let copied = sample.call("memcpy", &[0x9000, p, 2], 0x9000);
	let moved = sample.svc(216, &[p, 4096, 8192, 1], 0x10000) + 1;
	let failed = sample.svc(215, &[0x10000, 4096], u64::MAX) + 1;
	let index = sample.index();
	assert_eq!(byte(&index, mapped, p), (Some(0x22), None));
	assert_eq!(byte(&index, mapped, p + 1), (None, Some("file_mapping")));
	assert_eq!(byte(&index, copied, 0x9000), (Some(0x22), None));
	assert_eq!(byte(&index, moved, p), (None, Some("unmapped")));
	assert_eq!(byte(&index, moved, 0x10000), (Some(0x22), None));
	assert_eq!(byte(&index, failed, 0x10000), (Some(0x22), None));
	assert_eq!(byte(&index, failed, 0x11000), (None, Some("resized")));
}

#[test]
fn dup_replacement_close_range_and_incomplete_paths() {
	let mut sample = Sample::default();
	let path = 0x2000;
	sample.store(path, 0x6161616161616161);
	let opened = sample.call("openat", &[0, path], 2) - 1;
	sample.svc(25, &[2, 1030, 7], 7);
	sample.svc(436, &[2, 7, 4], 0);
	let active = sample.svc(63, &[7], 0);
	sample.call("dup2", &[19, 7], 7);
	let replaced = sample.svc(63, &[7], 0);
	sample.svc(436, &[2, u32::MAX as u64, 0], 0);
	let closed = sample.svc(63, &[2], 0);
	let index = sample.index();
	let origin = file(&index, active).unwrap();
	assert_eq!(origin.step, opened);
	assert!(origin.path.is_none());
	assert!(file(&index, replaced).is_none());
	assert!(file(&index, closed).is_none());
}

#[test]
fn recycled_addresses_only_use_tags_from_the_current_allocation() {
	for tag in [0, 0xb4] {
		let mut sample = Sample::default();
		let old = address::with_tag(0x4000, tag);
		let new = address::with_tag(0x4000, 0xb5);
		sample.call("malloc", &[8], old);
		let original = sample.store(old, 0x11);
		sample.call("free", &[old], 0);
		let allocated = sample.call("malloc", &[8], new);
		let written = sample.store(new, 0x22);
		let index = sample.index();
		for size in [8, 1024] {
			let resolve = |step, before| {
				address::resolve(&index, 1, step, before, 0x4000..0x4000 + size, || cortex_core::Result::Ok(()))
					.unwrap().observed(0x4000)
			};
			assert_eq!(resolve(original, false), Some(old));
			assert_eq!(resolve(allocated, true), Some(new));
			assert_eq!(resolve(written, false), Some(new));
		}
		assert_eq!(byte(&index, written, new), (Some(0x22), None));
	}
}

#[test]
fn unconfirmed_returns_cannot_replace_file_or_memory_state() {
	let mut sample = Sample::default();
	let p = 0x4000;
	sample.store(p, 0x6161);
	let first = sample.call("open", &[p], 3) - 1;
	sample.call_site("open", &[0x5000]);
	sample.row_at(0x30000, 0xd503201f, 0, &[3]);
	let read = sample.svc(63, &[3], 0);
	sample.call_site("malloc", &[16]);
	let unrelated = sample.row_at(0x30000, 0xd503201f, 0, &[p]);
	let index = sample.index();
	assert_eq!(file(&index, read).unwrap().step, first);
	assert_eq!(byte(&index, unrelated, p), (Some(0x61), None));
}

#[test]
fn mapping_lifetimes_cover_the_last_partial_page() {
	for page in [4096, 16384] {
		let mut sample = Sample::default();
		if page > 4096 {
			sample.call("getpagesize", &[], page);
		}
		let p = 0x20000;
		sample.store(p + page - 1, 0x45);
		let mapped = sample.call("mmap", &[0, 1, 3, 2], p);
		let replaced = sample.svc(222, &[p, 1, 3, 0x22], p) + 1;
		sample.store(p + page - 1, 0x2211);
		let unmapped = sample.svc(215, &[p, 1], 0) + 1;
		let index = sample.index();
		assert_eq!(byte(&index, mapped, p + page - 1), (None, Some("file_mapping")));
		assert_eq!(byte(&index, replaced, p + page - 1), (Some(0), None));
		assert_eq!(byte(&index, unmapped, p + page - 1), (None, Some("unmapped")));
		assert_eq!(byte(&index, unmapped, p + page), (Some(0x22), None));
	}
}

#[test]
fn marked_external_return_still_confirms_nonsequential_calls() {
	let mut sample = Sample::default();
	sample.call_site("calloc", &[2, 8]);
	let step = sample.row_at(0x30000, 0xd503201f, cortex_core::format::KTRACE_REC_EXT_RETURN, &[0x4000]);
	let index = sample.index();
	assert_eq!(byte(&index, step, 0x400f), (Some(0), None));
}

#[test]
fn partial_reuse_preserves_live_neighbours_across_blocks() {
	let mut sample = Sample::default();
	let old = address::with_tag(0x4040, 0xb4);
	let new = address::with_tag(0x4040, 0xb5);
	let neighbour = address::with_tag(0x4080, 0xb6);
	sample.call("malloc", &[8], old);
	sample.store(old, 0x11);
	sample.store(neighbour, 0x22);
	while sample.count < TRACE_PAGE_SIZE as u64 {
		sample.row(0xd503201f, 0, &[]);
	}
	sample.call("free", &[old], 0);
	sample.call("malloc", &[8], new);
	let step = sample.store(new, 0x33);
	let index = sample.index();
	let resolve = |range| address::resolve(&index, 1, step, false, range, || cortex_core::Result::Ok(())).unwrap();
	assert_eq!(resolve(0x4000..0x4080).observed(0x4040), Some(new));
	assert_eq!(resolve(0x4080..0x4090).observed(0x4080), Some(neighbour));
	assert!(matches!(resolve(0x4000..0x4400), address::Resolution::Ambiguous(tags) if tags == [0xb5, 0xb6]));
}

#[test]
fn released_or_reused_path_buffers_do_not_supply_a_filename() {
	let mut sample = Sample::default();
	let p = 0x4000;
	sample.call("malloc", &[8], p);
	sample.store(p, 0x6161);
	sample.call("free", &[p], 0);
	let stale = sample.call("open", &[p], 5) - 1;
	let first = sample.svc(63, &[5], 0);
	sample.call("malloc", &[8], p);
	let reused = sample.call("open", &[p], 6) - 1;
	sample.store(p, 0x6262);
	let second = sample.svc(63, &[6], 0);
	let index = sample.index();
	for (at, origin) in [(first, stale), (second, reused)] {
		let open = file(&index, at).unwrap();
		assert_eq!(open.step, origin);
		assert!(open.path.is_none());
	}
}
