use cortex_core::{
	KtrFile,
	engine::{
		diff::{self, Range},
		index::TraceIndex,
	},
	format::{
		KTRACE_FILE_MAGIC, KTRACE_REC_ATOMIC_SKIP, KTRACE_REC_EXT_RETURN, KTRACE_REC_FULL_REGS,
		KTRACE_REG_COUNT, KtrHeader, KtrTrailer, RawRecord, writer::KtrWriter,
	},
	model::VaRange,
};
use std::path::Path;

const NOP: u32 = 0xd503201f;
fn trace(path: &Path, base: u64, tid: u32, ops: &[(u64, u32, u16)]) -> TraceIndex {
	trace_with_mapping(path, base, tid, ops, base, None)
}
fn trace_with_mapping(
	path: &Path,
	base: u64,
	tid: u32,
	ops: &[(u64, u32, u16)],
	x0: u64,
	map: Option<String>,
) -> TraceIndex {
	let head = KtrHeader {
		magic: KTRACE_FILE_MAGIC,
		version: 2,
		target_pid: tid as i32,
		module_base: base,
		entry_pc: base,
		module_name: "fixture.so".into(),
		ranges: vec![VaRange {
			start: base,
			end: base + 0x4000,
		}],
	};
	let mut w = KtrWriter::create(path, &head).unwrap();
	let mut registers = [base; KTRACE_REG_COUNT];
	registers[0] = x0;
	for (i, &(offset, insn, flags)) in ops.iter().enumerate() {
		let full = i == 0;
		w.write_record(&RawRecord {
			timestamp: base + i as u64,
			pc: base + offset,
			reg_mask: if full { (1 << KTRACE_REG_COUNT) - 1 } else { 0 },
			tid,
			insn,
			cpu: (tid % 8) as u16,
			flags: flags | if full { KTRACE_REC_FULL_REGS } else { 0 },
			invocation_id: tid,
			reg_vals: registers,
			reg_count: if full { KTRACE_REG_COUNT as u8 } else { 0 },
		})
		.unwrap();
	}
	w.finish_with_trailer(&KtrTrailer {
		maps_raw: map,
		..Default::default()
	})
	.unwrap();
	let ix = TraceIndex::new(KtrFile::open(path).unwrap());
	ix.build_in(path.parent().unwrap());
	ix
}

fn from(tid: u32, start: u64) -> Range {
	Range {
		tid,
		start,
		end: None,
	}
}

#[test]
fn first_different_successor_and_original_step_on_each_side_survive_archive_and_aslr() {
	let d = tempfile::tempdir().unwrap();
	let mut ops = vec![(0, NOP, 0); 1024];
	ops.extend([(4, 0x54000040, 0), (12, NOP, 0), (16, NOP, 0)]);
	let a = trace(&d.path().join("left.ktr"), 0x1000, 3, &ops);
	let mut other = ops.clone();
	other.insert(0, (0, NOP, 0));
	other[1026].0 = 8;
	let raw = trace(&d.path().join("right.ktr"), 0x9000, 8, &other);
	let path = d.path().join("right.atr");
	raw.save_atr(&path).unwrap();
	let r = TraceIndex::open_atr(&path).unwrap();
	r.build_in(d.path());
	for b in [&raw, &r] {
		let diff = diff::compare(&a, b, from(3, 0), from(8, 1), true, |_, _| true).unwrap();
		assert_eq!((diff.reason, diff.matched), ("path", 1025));
		let prev = diff.previous.unwrap();
		assert_eq!((prev.left.unwrap().step, prev.right.unwrap().step), (1024, 1025));
		let (l, r) = (diff.at.left.unwrap(), diff.at.right.unwrap());
		assert_eq!((l.step, r.step), (1025, 1026));
		assert_eq!(
			(l.location.as_str(), r.location.as_str()),
			("fixture.so+0xc", "fixture.so+0x8")
		);
		assert_eq!(a.rows(3, l.step, 1, None).unwrap()[0].pc, 0x100c);
		assert_eq!(b.rows(8, r.step, 1, None).unwrap()[0].pc, 0x9008);
		let ranks = diff::functions(&a, b, [3, 8], || false).unwrap();
		assert_eq!(ranks[0].right.self_steps, ranks[0].left.self_steps + 1);
	}
}

#[test]
fn identical_counts_in_different_order_code_changes_boundaries_and_shorter_ranges() {
	let d = tempfile::tempdir().unwrap();
	let ops = [(0, NOP, 0), (4, NOP, 0), (8, NOP, 0), (12, NOP, 0), (16, NOP, 0)];
	let range = from(5, 0);
	let a = trace(&d.path().join("a.ktr"), 0x1000, 5, &ops);
	let eq = diff::compare(&a, &a, range, range, true, |_, _| true).unwrap();
	assert_eq!((eq.reason, eq.matched), ("equal", 5));
	assert!(eq.at.left.is_none() && eq.at.right.is_none());
	let mut opposite = ops;
	opposite.swap(2, 3);
	let b = trace(&d.path().join("b.ktr"), 0x3000, 5, &opposite);
	assert_eq!(
		diff::compare(&a, &b, range, range, true, |_, _| true)
			.unwrap()
			.matched,
		2
	);
	assert!(diff::functions(&a, &b, [5, 5], || false).unwrap().is_empty());
	let clipped = Range {
		end: Some(2),
		..range
	};
	let tail = diff::compare(&a, &a, clipped, range, true, |_, _| true).unwrap();
	assert_eq!(tail.reason, "left_end");
	assert!(tail.at.left.is_none());
	assert_eq!(tail.at.right.unwrap().step, 3);
	assert_eq!(
		diff::compare(&a, &a, range, clipped, true, |_, _| true)
			.unwrap()
			.reason,
		"right_end"
	);
	for (word, flags, reason) in [
		(0xd503205f, 0, "instruction"),
		(NOP, KTRACE_REC_ATOMIC_SKIP, "boundary"),
	] {
		let mut changed = ops;
		changed[0] = (0, word, flags);
		let b = trace(&d.path().join("edit.ktr"), 0xa000, 5, &changed);
		let diff = diff::compare(&a, &b, range, range, true, |_, _| true).unwrap();
		assert_eq!(diff.reason, reason);
		if reason == "instruction" {
			assert_eq!(
				diff::compare(&a, &b, range, range, false, |_, _| true)
					.unwrap()
					.reason,
				"equal"
			);
		}
		assert!(diff.previous.is_none());
	}
	assert!(diff::compare(&a, &a, range, range, true, |_, _| false).is_err());
	assert!(diff::compare(&a, &a, from(5, 6), range, true, |_, _| true).is_err());
}

#[test]
fn an_untraced_indirect_call_can_change_target_while_the_return_pc_matches() {
	let d = tempfile::tempdir().unwrap();
	let ops = [(0, 0xd63f0000, 0), (4, NOP, KTRACE_REC_EXT_RETURN), (8, NOP, 0)];
	let mapping = |base: u64| {
		format!(
			"{base:x}-{:x} r-xp 00001000 00:00 0 /lib/sample.so",
			base + 0x1000
		)
	};
	let a = trace_with_mapping(
		&d.path().join("a.ktr"),
		0x1000,
		1,
		&ops,
		0xa020,
		Some(mapping(0xa000)),
	);
	for (offset, expected) in [(0x20, "equal"), (0x24, "call_target"), (0x2024, "unmapped")] {
		let b = trace_with_mapping(
			&d.path().join("b.ktr"),
			0x2000,
			4,
			&ops,
			0x20000 + offset,
			Some(mapping(0x20000)),
		);
		let diff = diff::compare(&a, &b, from(1, 0), from(4, 0), false, |_, _| true).unwrap();
		assert_eq!(diff.reason, expected);
		if expected == "call_target" {
			assert_eq!(diff.matched, 0);
			assert_eq!(diff.at.right.unwrap().target.as_deref(), Some("sample.so+0x1024"));
		}
	}
}
