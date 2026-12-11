use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use cortex_core::engine::index::{CallSort, TRACE_PAGE_SIZE, TraceIndex};
use cortex_core::format::writer::KtrWriter;
use cortex_core::format::{
	KTRACE_FILE_MAGIC, KTRACE_REC_FULL_REGS, KTRACE_REG_COUNT, KtrHeader, KtrTrailer, RawRecord,
};
use cortex_core::model::VaRange;
use cortex_core::{DecodeOptions, KtrFile, stream_decode};

struct TempTrace(PathBuf);

impl Drop for TempTrace {
	fn drop(&mut self) {
		let _ = std::fs::remove_file(&self.0);
	}
}

#[test]
fn indexed_pages_match_stream_replay_across_threads_and_page_boundaries() {
	let nonce = SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.unwrap()
		.as_nanos();
	let trace = TempTrace(
		std::env::temp_dir().join(format!("cortex-index-{}-{nonce}.ktr", std::process::id())),
	);
	let base = 0x8000;
	let header = KtrHeader {
		magic: KTRACE_FILE_MAGIC,
		version: 2,
		target_pid: 4,
		module_base: base,
		entry_pc: base,
		module_name: "fixture.so".into(),
		ranges: vec![VaRange {
			start: base,
			end: base + 0x1000,
		}],
	};
	let mut writer = KtrWriter::create(&trace.0, &header).unwrap();
	let total = TRACE_PAGE_SIZE + 80;
	for physical in 0..total {
		let step = match physical {
			i if i == TRACE_PAGE_SIZE - 1 => i + 1,
			TRACE_PAGE_SIZE => physical - 1,
			_ => physical,
		};
		let invocation_boundary = TRACE_PAGE_SIZE + 60;
		let mut regs = [0; KTRACE_REG_COUNT];
		regs[0] = step as u64;
		let first = step == 0 || step == invocation_boundary;
		let mut record = RawRecord {
			timestamp: step as u64,
			pc: base + 4 * (step % 64) as u64,
			reg_mask: if first {
				(1 << KTRACE_REG_COUNT) - 1
			} else {
				1
			},
			tid: 4,
			insn: if step == TRACE_PAGE_SIZE - 1 {
				0xf940_0020
			} else {
				0x9400_4000
			},
			cpu: 0,
			flags: if first { KTRACE_REC_FULL_REGS } else { 0 },
			invocation_id: u32::from(step >= invocation_boundary),
			reg_vals: regs,
			reg_count: if first { KTRACE_REG_COUNT as u8 } else { 1 },
		};
		writer.write_record(&record).unwrap();
		if step % 15 == 0 {
			record.tid = 7;
			writer.write_record(&record).unwrap();
		}
	}
	writer.finish_with_trailer(&KtrTrailer::default()).unwrap();

	let index = TraceIndex::new(KtrFile::open(&trace.0).unwrap());
	index.build();
	let status = index.status();
	assert!(status.done && status.error.is_none());
	assert_eq!(status.threads.len(), 2);
	assert_eq!(status.threads[0].step_count, total as u64);
	assert!(index.steps(4, 2).unwrap().is_empty());

	let mut expected = Vec::new();
	stream_decode(
		&KtrFile::open(&trace.0).unwrap(),
		&DecodeOptions {
			tid: Some(4),
			..Default::default()
		},
		|step| {
			expected.push(step);
			Ok(true)
		},
	)
	.unwrap();
	std::fs::remove_file(&trace.0).unwrap();
	let memory_filter = index
		.filter(4, "mem", "ldr", 0, total as u64, || false)
		.unwrap();
	assert_eq!(memory_filter.count, 1);
	assert_eq!(
		index.rows(4, 0, 1, Some(&memory_filter)).unwrap()[0].step,
		(TRACE_PAGE_SIZE - 1) as u64
	);
	let memory = index.memory(4, TRACE_PAGE_SIZE as u64 + 1, 0, 8).unwrap();
	assert_eq!(memory.len(), 8);
	assert_eq!(memory[1].value, (TRACE_PAGE_SIZE >> 8) as u8);
	let mut pages = index.steps(4, 0).unwrap();
	assert_eq!(pages.last().unwrap().mem[0].value, TRACE_PAGE_SIZE as u64);
	pages.extend(index.steps(4, 1).unwrap());
	assert_eq!(pages.len(), expected.len());
	for (actual, expected) in pages.iter().zip(&expected) {
		assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
	}
	let calls = index.call_rows(4, 0, status.threads[0].call_count).unwrap();
	assert_eq!(
		calls
			.iter()
			.filter(|row| row.node.parent_id.is_none())
			.count(),
		2
	);
	assert!(calls[0].has_children);
	assert!(!calls[33].has_children);
	assert_eq!(calls[33].continuing_depths, vec![0]);
	assert_eq!(calls[33].node.start_step, 32);
	let caller_id = calls[33].node.parent_id.unwrap();
	assert_eq!(
		calls[33].caller_name.as_deref(),
		Some(calls[caller_id as usize].node.name.as_str())
	);
	assert_eq!(calls[0].node.end_step, (TRACE_PAGE_SIZE + 59) as u64);

	let matches = |tid, folded, start, focus| {
		index.search_calls(tid, " FIxtuRe.so!SuB_ ", folded, start, 1, focus).unwrap()
	};
	let tail = calls.iter().rfind(|row| row.node.parent_id.is_none()).unwrap().node.id;
	let page = matches(4, false, 1, Some(tail));
	assert_eq!(page.count, 2);
	assert_eq!(page.rows[0].id, tail);
	assert_eq!(page.location.unwrap().ordinal, 1);
	assert!(matches(4, true, 2, Some(1)).rows.is_empty());
	assert!(matches(7, false, 0, None).rows.iter().all(|row| row.tid == 7));
	let external = &calls[1].node.name;
	assert!(index.search_calls(4, external, false, 0, 1, None).unwrap().count > 0);
	assert_eq!(index.search_calls(4, external, true, 0, 1, None).unwrap().count, 0);

	for sort in [CallSort::Name, CallSort::Steps] {
		let mut expected: Vec<_> = calls.iter().map(|row| &row.node).collect();
		match sort {
			CallSort::Name => expected.sort_by_key(|n| (n.name.to_lowercase(), &n.name, n.id)),
			CallSort::Steps => expected.sort_by_key(|n| (std::cmp::Reverse(n.total_steps), n.id)),
			CallSort::Call => unreachable!(),
		}
		let start = expected.len() / 2;
		let id = expected[start].id;
		let page = index.sorted_calls(4, "", false, sort, start, 2, Some(id)).unwrap();
		assert_eq!(page.count, expected.len());
		assert_eq!(page.location.unwrap().ordinal, start);
		assert_eq!([page.rows[0].node.id, page.rows[1].node.id], [id, expected[start + 1].id]);
		let folded = index.sorted_calls(4, "", true, sort, 0, 2, Some(1)).unwrap();
		let parent = folded.location.unwrap();
		assert_eq!(folded.rows[parent.ordinal].node.id, caller_id);
		assert!(folded.rows[parent.ordinal].folded_library_calls > 0);
		let filtered = index.sorted_calls(4, external, true, sort, 0, 1, Some(1)).unwrap();
		assert!(filtered.location.is_none());
		assert!(filtered.rows.is_empty());
	}
}

#[test]
fn atr_reopens_without_its_source_and_can_be_saved_again() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("cache-test.ktr");
	let header = KtrHeader {
		magic: KTRACE_FILE_MAGIC,
		version: 2,
		target_pid: 1,
		module_base: 0,
		entry_pc: 0,
		module_name: "test".into(),
		ranges: vec![],
	};
	let write = |pc| {
		let mut writer = KtrWriter::create(&path, &header).unwrap();
		let record = RawRecord {
			timestamp: 1,
			pc,
			reg_mask: 0,
			tid: 1,
			insn: 0xd503201f,
			cpu: 0,
			flags: 0,
			invocation_id: 1,
			reg_vals: [0; KTRACE_REG_COUNT],
			reg_count: 0,
		};
		writer.write_record(&record).unwrap();
		writer.finish_with_trailer(&KtrTrailer::default()).unwrap();
	};
	let archive = dir.path().join("analysis.atr");
	let renamed = dir.path().join("moved.atr");
	write(4);
	let original = TraceIndex::new(KtrFile::open(&path).unwrap());
	assert!(original.save_atr(&archive).is_err());
	original.build();
	original.save_atr(&archive).unwrap();
	assert!(original.save_atr(&path).is_err());
	let size = std::fs::metadata(&archive).unwrap().len();
	write(8);
	let fresh = TraceIndex::new(KtrFile::open(&path).unwrap());
	fresh.build();
	assert_eq!(fresh.steps(1, 0).unwrap()[0].pc, 8);
	std::fs::remove_file(&path).unwrap();
	std::fs::rename(&archive, &renamed).unwrap();
	let restored = TraceIndex::open_atr(&renamed).unwrap();
	restored.build();
	assert_eq!(restored.status().phase, "restoring");
	assert_eq!(restored.steps(1, 0).unwrap()[0].pc, 4);
	assert_eq!(restored.search_calls(1, "sub_4", false, 0, 1, None).unwrap().rows[0].start_step, 0);
	assert_eq!(restored.status().threads[0].step_count, 1);
	assert_eq!(restored.session().path, renamed.to_string_lossy());
	restored.save_atr(&archive).unwrap();
	assert!(std::fs::metadata(&archive).unwrap().len().abs_diff(size) < 100);
	let copy = TraceIndex::open_atr(&archive).unwrap();
	copy.build();
	assert_eq!(copy.call_rows(1, 0, 1).unwrap()[0].node.target_va, 4);
	std::fs::write(&archive, b"truncated archive").unwrap();
	assert!(TraceIndex::open_atr(&archive).is_err());
}

#[test]
fn strings_span_pages_and_keep_overwritten_text_in_standalone_archives() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("strings.ktr");
	let archive = dir.path().join("strings.atr");
	let header = KtrHeader {
		magic: KTRACE_FILE_MAGIC,
		version: 2,
		target_pid: 4,
		module_base: 0x8000,
		entry_pc: 0x8000,
		module_name: "fixture".into(),
		ranges: vec![],
	};
	let mut writer = KtrWriter::create(&path, &header).unwrap();
	let base = 0xb400_0000_0000_003cu64;
	let mut emit = |tid, ts, address, value: &[u8], insn| {
		let mut vals = [0; KTRACE_REG_COUNT];
		let mut little = [0; 8];
		little[..value.len()].copy_from_slice(value);
		vals[0] = u64::from_le_bytes(little);
		vals[1] = address;
		writer
			.write_record(&RawRecord {
				timestamp: ts,
				pc: 0x8000,
				reg_mask: 3,
				tid,
				insn,
				cpu: 0,
				flags: 0,
				invocation_id: 0,
				reg_vals: vals,
				reg_count: 2,
			})
			.unwrap();
	};
	for i in 0..TRACE_PAGE_SIZE - 1 {
		emit(4, i as u64, base, b"", 0xd503201f);
	}
	let start = (TRACE_PAGE_SIZE - 1) as u64;
	emit(4, start, base, b"previous", 0xf9000020);
	emit(4, start + 1, base + 8, b"-all", 0xb9000020);
	emit(4, start + 2, base, b"replaced", 0xf9000020);
	emit(
		4,
		start + 3,
		base + 32,
		&"中文测试".as_bytes()[..8],
		0xf9000020,
	);
	emit(
		4,
		start + 4,
		base + 40,
		&"中文测试".as_bytes()[8..],
		0xb9000020,
	);
	emit(7, 0, base, b"separate", 0xf9000020);
	writer.finish_with_trailer(&KtrTrailer::default()).unwrap();
	let verify = |index: &TraceIndex| {
		let (count, page) = index.string_page("", 0, 100).unwrap();
		assert_eq!(count, 4);
		for (tid, address, text) in [
			(4, base, "previous-all"),
			(4, base, "replaced-all"),
			(4, base + 32, "中文测试"),
			(7, base, "separate"),
		] {
			let s = page.iter().find(|s| &*s.text == text).unwrap();
			assert_eq!((s.tid, s.address), (tid, address));
			let bytes: Vec<_> = index
				.memory(tid, s.step, address, text.len())
				.unwrap()
				.into_iter()
				.map(|c| c.value)
				.collect();
			assert_eq!(bytes, text.as_bytes());
		}
		let (hits, rows) = index.string_page("-all", 1, 1).unwrap();
		assert_eq!((hits, rows.len()), (2, 1));
		assert_eq!(index.string_page("-all", 2, 1).unwrap().1.len(), 0);
	};
	let index = TraceIndex::new(KtrFile::open(&path).unwrap());
	index.build();
	verify(&index);
	index.save_atr(&archive).unwrap();
	std::fs::remove_file(path).unwrap();
	let saved = TraceIndex::open_atr(&archive).unwrap();
	saved.build();
	verify(&saved);
}
