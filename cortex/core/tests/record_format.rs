use cortex_core::engine::index::{TRACE_PAGE_SIZE, TraceIndex};
use cortex_core::format::{
	KTRACE_FILE_MAGIC, KTRACE_HEADER_SIZE, KTRACE_REC_FULL_REGS as FULL, KTRACE_REC_MEM_SNAP as SNAP,
	KTRACE_REC_VEC_HI as HIGH, KTRACE_REC_VEC_REGS as VEC, KTRACE_TRAILER_MAGIC,
};
use cortex_core::model::Integrity;
use cortex_core::{DecodeOptions, KtrFile, stream_decode};

const NOP: u32 = 0xd503201f;

fn row(key: (u32, u32, u64), flags: u16, insn: u32, mask: u64, values: &[u64]) -> Vec<u8> {
	let (tid, invocation, tick) = key;
	let pc = if flags == SNAP { 0x8000 } else { 0x1000 + tick * 4 };
	[tick, pc, mask, tid as u64 | (insn as u64) << 32, (flags as u64) << 16 | (invocation as u64) << 32]
		.into_iter().chain(values.iter().copied()).flat_map(u64::to_le_bytes).collect()
}

fn sample(body: &[u8], flags: u32, missing: Option<u64>, cfg: u32) -> tempfile::NamedTempFile {
	let mut data = vec![0; KTRACE_HEADER_SIZE];
	data[..4].copy_from_slice(&KTRACE_FILE_MAGIC.to_le_bytes());
	data[4] = 2;
	data[16..24].copy_from_slice(&0x1000u64.to_le_bytes());
	data[24..32].copy_from_slice(&0x1000u64.to_le_bytes());
	data.extend(body);
	let offset = data.len() as u64;
	let size = body.len() as u64;
	let len = if missing.is_some() { 112u32 } else { 104 };
	data.extend(1u32.to_le_bytes());
	data.extend(len.to_le_bytes());
	for word in [1000000, 2, 0, 0, 0, cfg as u64, 0, size, size, 0, 0, 0, 2 | ((flags as u64 | 3) << 32)] {
		data.extend(word.to_le_bytes());
	}
	if let Some(count) = missing {
		data.extend(count.to_le_bytes());
	}
	for word in [offset, len as u64 + 40, 1, KTRACE_TRAILER_MAGIC as u64 | (1 << 32)] {
		data.extend(word.to_le_bytes());
	}
	let file = tempfile::NamedTempFile::new().unwrap();
	std::fs::write(file.path(), data).unwrap();
	file
}

#[test]
fn vector_banks_attach_to_one_step_and_survive_archiving() {
	let a = (7, 1, 1);
	let b = (7, 1, 2);
	let body = [
		row(a, FULL, 0x94000004, 3, &[17, 34]),
		row(a, VEC | FULL, 3, 3, &[0x99, 0x77]),
		row(a, VEC | FULL | HIGH, 0x8000, 3 << 30, &[u64::MAX, 0x1234]),
		row(a, SNAP, 8, 1, &[0x55]),
		row(b, 0, NOP, 2, &[51]),
		row(b, VEC, 3, 1, &[0]),
		row(b, VEC | HIGH, 0x8000, 1 << 31, &[0x56]),
	].concat();
	let file = sample(&body, 256, Some(0), 0);
	let ktr = KtrFile::open(file.path()).unwrap();
	let mut streamed = Vec::new();
	stream_decode(&ktr, &DecodeOptions::default(), |row| {
		streamed.push(row);
		Ok(true)
	}).unwrap();
	assert_eq!(streamed.len(), 2);
	let index = TraceIndex::new(ktr);
	index.prepare().unwrap();
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("sample.atr");
	index.save_atr(&path).unwrap();
	let reopened = TraceIndex::open_atr(&path).unwrap();
	for idx in [&index, &reopened] {
		idx.prepare().unwrap();
		assert_eq!(idx.session_info().capture.vec_missing, Some(0));
		assert_eq!(idx.session_info().vector_coverage(), "no_reported_gaps");
		let rows = idx.rows(7, 0, 8, None).unwrap();
		assert_eq!(rows.len(), 2);
		assert_eq!(&rows[0].regs[..2], &[17, 34]);
		assert_eq!(&rows[1].regs[..2], &[17, 51]);
		assert_eq!(rows[1].step, 1);
		assert_eq!(rows[0].mem[0].value, Some(0x55));
		for i in 0..2 {
			assert_eq!(rows[i].vectors, streamed[i].vectors);
			assert_eq!(rows[i].regs, streamed[i].regs);
		}
		let mut values = rows[0].vectors.as_ref().unwrap().values();
		assert_eq!(values.next().unwrap().unwrap(), "0x00000000000000770000000000000099");
		assert_eq!(values.next().unwrap().unwrap(), "0x00000000000000000000000000000000");
		assert_eq!(values.next(), Some(None));
		let current = rows[1].vectors.as_ref().unwrap();
		assert_eq!(current.words[0], [0, 0x77]);
		assert_eq!(current.words[31], [u64::MAX, 0x56]);
	}
}

#[test]
fn unknown_vectors_do_not_leak_between_steps_threads_or_invocations() {
	let mut body = Vec::new();
	for (tid, invocation, tick, flags, valid, value) in [
		(7, 1, 1, FULL, 1, Some(100)), (8, 1, 2, FULL, 1, Some(200)),
		(7, 1, 3, FULL, 0, None), (7, 1, 4, 0, 0, None),
		(7, 1, 5, FULL, 1, Some(300)), (7, 2, 6, 0, 1, Some(400)),
		(8, 1, 7, 0, 0, None),
	] {
		let key = (tid, invocation, tick);
		body.extend(row(key, 0, NOP, 0, &[]));
		if flags == FULL || value.is_some() {
			body.extend(row(key, VEC | flags, valid, value.is_some() as u64, value.as_slice()));
		}
	}
	let file = sample(&body, 256, Some(2), 0);
	let idx = TraceIndex::new(KtrFile::open(file.path()).unwrap());
	idx.prepare().unwrap();
	assert_eq!(idx.session_info().capture.integrity, Integrity::Partial);
	let rows = idx.steps(7, 0).unwrap();
	let states: Vec<_> = rows.iter().map(|r| r.vectors.as_ref().unwrap().valid).collect();
	assert_eq!(states, [1, 0, 0, 1, 0]);
	assert_eq!(rows[3].vectors.as_ref().unwrap().words[0][0], 300);
	assert_eq!(idx.steps(8, 0).unwrap()[1].vectors.as_ref().unwrap().words[0][0], 200);
}

#[test]
fn vectors_are_available_on_random_page_reads() {
	let mut body = row((7, 1, 1), FULL, NOP, 0, &[]);
	body.extend(row((7, 1, 1), VEC | FULL, 1, 2, &[9]));
	for tick in 2..=TRACE_PAGE_SIZE as u64 + 1 {
		body.extend(row((7, 1, tick), 0, NOP, 0, &[]));
	}
	let file = sample(&body, 0, None, 0);
	let idx = TraceIndex::new(KtrFile::open(file.path()).unwrap());
	idx.prepare().unwrap();
	assert_eq!(idx.steps(7, 1).unwrap()[0].vectors.as_ref().unwrap().words[0], [0, 9]);
}

#[test]
fn vector_stats_distinguish_absent_disabled_missing_and_truncated() {
	let body = row((7, 1, 1), FULL, NOP, 0, &[]);
	for (flags, missing, cfg, expected) in [
		(0, None, 0, "unknown"), (256, Some(0), 256, "disabled"), (128, None, 0, "partial"),
		(256, Some(u64::MAX), 0, "partial"),
	] {
		let file = sample(&body, flags, missing, cfg);
		let idx = TraceIndex::new(KtrFile::open(file.path()).unwrap());
		idx.prepare().unwrap();
		assert_eq!(idx.session_info().capture.vec_missing, missing);
		assert_eq!(idx.session_info().vector_coverage(), expected);
		assert!(idx.steps(7, 0).unwrap()[0].vectors.is_none());
	}
	let file = sample(&body, 256, None, 0);
	assert!(KtrFile::open(file.path()).is_err());
}

#[test]
fn malformed_vector_records_are_rejected_in_both_readers() {
	let a = (7, 1, 1);
	let parent = row(a, 0, NOP, 0, &[]);
	let bank = row(a, VEC | FULL, 1, 0, &[]);
	for body in [
		bank.clone(),
		[parent.clone(), bank.clone(), bank.clone()].concat(),
		[parent.clone(), bank.clone(), row(a, VEC | HIGH, 0, 0, &[])].concat(),
		[parent.clone(), row((8, 1, 1), VEC, 0, 0, &[])].concat(),
		[parent.clone(), row(a, HIGH, 0, 0, &[])].concat(),
		[parent.clone(), row(a, VEC | SNAP, 0, 0, &[])].concat(),
		[parent.clone(), row(a, VEC, 65536, 0, &[])].concat(),
		[parent.clone(), row(a, VEC, 1, 1, &[])].concat(),
		[parent.clone(), row(a, VEC, 0, 1 << 32, &[0])].concat(),
		[parent.clone(), row((7, 1, 2), VEC, 0, 0, &[])].concat(),
		[parent, row((7, 2, 1), VEC, 0, 0, &[])].concat(),
	] {
		let file = sample(&body, 0, None, 0);
		let ktr = KtrFile::open(file.path()).unwrap();
		assert!(stream_decode(&ktr, &DecodeOptions::default(), |_| Ok(true)).is_err());
		assert!(TraceIndex::new(ktr).prepare().is_err());
	}
}

#[test]
fn invocation_views_keep_steps_calls_and_string_histories_separate() {
	let mut body = Vec::new();
	let mut tick = 0;
	let shared = u64::from_le_bytes(*b"shared\0\0");
	for (tid, inv) in [(7, 1), (8, 10), (7, 2), (7, 3)] {
		let n = if inv == 2 { 5 } else { 2 };
		for i in 0..n {
			let key = (tid, inv, tick);
			tick += 1;
			let insn = if i == n - 1 { 0xd65f03c0 } else { 0x94000004 };
			body.extend(row(key, if i == 0 { FULL } else { 0 }, insn, 0, &[]));
			if i == 0 || i == 2 {
				body.extend(row(key, SNAP, 8, 1, &[shared]));
			} else if i == 1 && inv == 2 {
				body.extend(row(key, SNAP, 8, 1, &[0]));
			}
		}
	}
	let file = sample(&body, 0, None, 0);
	let index = TraceIndex::new(KtrFile::open(file.path()).unwrap());
	index.prepare().unwrap();
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("calls.atr");
	index.save_atr(&path).unwrap();
	let archive = TraceIndex::open_atr(&path).unwrap();
	for idx in [&index, &archive] {
		idx.prepare().unwrap();
		let calls = idx.invocations(7, || false).unwrap();
		assert_eq!(calls.iter().map(|c| (c.id, c.first, c.last)).collect::<Vec<_>>(), [(1, 0, 1), (2, 2, 6), (3, 7, 8)]);
		let strings = |scope| idx.scoped_strings(scope, "shared", 0, 10).unwrap().1.into_iter()
			.map(|s| (s.invocation_id, s.step, s.history.last_step, s.history.occurrences)).collect::<Vec<_>>();
		assert_eq!(strings(None).len(), 4);
		assert_eq!(strings(Some((7, None))), [(1, 0, 0, 1), (2, 2, 4, 2), (3, 7, 7, 1)]);
		assert_eq!(strings(Some((7, Some([2, 7])))), [(2, 2, 4, 2)]);
		assert!(strings(Some((8, Some([2, 7])))).is_empty());
		assert_eq!(strings(Some((8, None))), [(10, 0, 0, 1)]);
		let (total, page) = idx.scoped_strings(Some((7, None)), "", 1, 1).unwrap();
		assert_eq!((total, page[0].invocation_id), (3, 2));
		let mut request = cortex_core::engine::index::CallSearchRequest {
			tid: 7, query: String::new(), fold_libraries: false, sort: Default::default(),
			start: 0, count: 16, stride: 1, call_id: None, range: Some([2, 7]),
		};
		let full = idx.sorted_calls(&request).unwrap();
		assert!(full.count >= 3);
		assert!(full.rows.iter().all(|r| r.node.invocation_id == 2));
		request.stride = 2;
		let sampled = idx.sorted_calls(&request).unwrap();
		assert_eq!(sampled.count, full.count);
		assert_eq!(sampled.rows.iter().map(|r| r.node.id).collect::<Vec<_>>(),
			full.rows.iter().step_by(2).map(|r| r.node.id).collect::<Vec<_>>());
	}
}

#[test]
fn string_pages_distinguish_the_caller_from_child_bodies() {
	let mut body = Vec::new();
	for (tick, (pc, insn, text)) in [
		(0x1000u64, 0x94000004, *b"root one"),
		(0x1010, 0xd4000001, *b"child A!"),
		(0x1014, 0xd65f03c0, *b"child B!"),
		(0x1004, 0x14000001, *b"root two"),
	].into_iter().enumerate() {
		let key = (7, 1, tick as u64);
		let mut record = row(key, if tick == 0 { FULL } else { 0 }, insn, 0, &[]);
		record[8..16].copy_from_slice(&pc.to_le_bytes());
		body.extend(record);
		body.extend(row(key, SNAP, 8, 1, &[u64::from_le_bytes(text)]));
	}
	let file = sample(&body, 0, None, 0);
	let index = TraceIndex::new(KtrFile::open(file.path()).unwrap());
	index.prepare().unwrap();
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("strings.atr");
	index.save_atr(&path).unwrap();
	let archive = TraceIndex::open_atr(&path).unwrap();
	for idx in [&index, &archive] {
		idx.prepare().unwrap();
		let scope = Some((7, Some([0, 4])));
		let page = |call, text: &str, start, count| {
			let (total, rows) = idx.string_results(scope, call, text, start, count).unwrap();
			(total, rows.into_iter().map(|s| s.step).collect::<Vec<_>>())
		};
		assert_eq!(page(None, "", 0, 8), (4, vec![0, 1, 2, 3]));
		assert_eq!(page(Some(0), "", 0, 8), (2, vec![0, 3]));
		assert_eq!(page(Some(0), "child", 0, 8), (0, vec![]));
		assert_eq!(page(Some(1), "child", 1, 1), (2, vec![2]));
		assert_eq!(page(None, "child", 0, 8), (2, vec![1, 2]));
	}
}

#[test]
fn repeated_invocation_ids_do_not_include_intervening_calls() {
	let mut body = Vec::new();
	for (tick, inv) in [(1, 3), (2, 6), (3, 3)] {
		let key = (7, inv, tick);
		body.extend(row(key, FULL, 0x94000004, 0, &[]));
		body.extend(row(key, SNAP, 8, 1, &[u64::from_le_bytes(*b"shared\0\0")]));
	}
	let file = sample(&body, 0, None, 0);
	let index = TraceIndex::new(KtrFile::open(file.path()).unwrap());
	index.prepare().unwrap();
	assert_eq!(index.invocations(7, || false).unwrap().len(), 2);
	let spans = index.invocation_spans(7).unwrap();
	assert_eq!(spans.len(), 3);
	for (span, id) in spans.iter().zip([3, 6, 3]) {
		assert_eq!(span.id, id);
		assert_eq!(span.steps, 1);
		let range = [span.first, span.last + 1];
		let (count, page) = index.scoped_strings(Some((7, Some(range))), "shared", 0, 8).unwrap();
		assert_eq!(count, 1);
		assert_eq!((page[0].invocation_id, page[0].step, page[0].history.occurrences), (id, span.first, 1));
	}
}
