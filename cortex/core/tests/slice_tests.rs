use cortex_core::engine::{
	index::TraceIndex,
	taint::{Request, Seed},
};
use cortex_core::format::{
	KTRACE_FILE_MAGIC, KTRACE_REC_ATOMIC_SKIP, KTRACE_REC_FULL_REGS, KTRACE_REC_FUNC_RETURN,
	KTRACE_REG_COUNT, KtrHeader, KtrTrailer, RawRecord, writer::KtrWriter,
};
use cortex_core::{
	KtrFile,
	model::{TrailerMetaInfo, VaRange},
};
use serde_json::Value;
use std::{cell::Cell, fs, path::Path};

fn fixture(dir: &Path, dropped_records: u64) -> TraceIndex {
	let path = dir.join("slice.ktr");
	let header = KtrHeader {
		magic: KTRACE_FILE_MAGIC,
		version: 2,
		target_pid: 1,
		module_base: 0x1000,
		entry_pc: 0x1000,
		module_name: "fixture.so".into(),
		ranges: vec![VaRange {
			start: 0x1000,
			end: 0x2000,
		}],
	};
	let mut writer = KtrWriter::create(&path, &header).unwrap();
	let mut regs = [0; KTRACE_REG_COUNT];
	regs[2] = 0x4000;
	for step in 0..=213 {
		let (insn, flags) = match step {
			0 => (0xd2800020, KTRACE_REC_FULL_REGS),
			100 => (0x91000421, KTRACE_REC_FULL_REGS),
			209 => (0xf9000040, 0),
			210 => (0xf9400043, 0),
			211 => (0xd503201f, KTRACE_REC_ATOMIC_SKIP),
			212 => (0xd65f03c0, 0),
			213 => (0x91000400, KTRACE_REC_FUNC_RETURN),
			_ if step % 2 == 1 => (0x91000400, 0),
			_ => (0x91000421, 0),
		};
		writer
			.write_record(&RawRecord {
				pc: 0x1000 + step * 4,
				timestamp: step,
				insn,
				flags,
				tid: 5,
				invocation_id: 3,
				cpu: 0,
				reg_mask: (1 << KTRACE_REG_COUNT) - 1,
				reg_count: KTRACE_REG_COUNT as u8,
				reg_vals: regs,
			})
			.unwrap();
		match step {
			0 => regs[0] = 1,
			1..=208 if step % 2 == 1 => regs[0] += 1,
			1..=208 => regs[1] += 1,
			210 => regs[3] = regs[0],
			_ => {}
		}
	}
	let meta = TrailerMetaInfo {
		cntfrq: 0,
		total_steps: 214,
		dropped_records,
		ext_skips: 0,
		atomic_skips: 1,
		cfg_flags: 0,
	};
	writer
		.finish_with_trailer(&KtrTrailer {
			meta: Some(meta),
			..Default::default()
		})
		.unwrap();
	let index = TraceIndex::new(KtrFile::open(&path).unwrap());
	index.build_in(dir);
	index
}

fn register(step: u64, reg: u8, forward: bool, after: bool) -> Request {
	Request {
		tid: 5,
		step,
		seed: Seed::Register {
			register: reg,
			width: 8,
		},
		forward,
		after,
	}
}

#[test]
fn exports_linked_dynamic_steps_across_batches_from_raw_and_saved_analysis() {
	let dir = tempfile::tempdir().unwrap();
	let raw = fixture(dir.path(), 0);
	let archive = dir.path().join("slice.atr");
	raw.save_atr(&archive).unwrap();
	let restored = TraceIndex::open_atr(&archive).unwrap();
	restored.build_in(dir.path());
	let out = dir.path().join("result.json");
	for index in [&raw, &restored] {
		let batches = Cell::new(0);
		let summary = index
			.export_slice(
				&out,
				register(208, 0, false, true),
				|| false,
				|_| batches.set(batches.get() + 1),
			)
			.unwrap();
		assert!(batches.get() >= 2);
		assert_eq!(summary.stop.reason, "All sources resolved");
		let file: Value = serde_json::from_slice(&fs::read(&out).unwrap()).unwrap();
		let steps = file["nodes"].as_array().unwrap();
		let expected: Vec<_> = (1u32..208).step_by(2).rev().map(u64::from).chain([0]).collect();
		assert_eq!(
			steps
				.iter()
				.map(|n| n["step"].as_u64().unwrap())
				.collect::<Vec<_>>(),
			expected
		);
		assert_eq!(steps[0]["edges"][0]["via"], serde_json::json!([null]));
		assert_eq!(steps[1]["edges"][0]["via"], serde_json::json!([207]));
		assert_eq!(file["header"]["criterion"]["step"], 208);
		assert_eq!(file["header"]["origin"]["pc"], "0x1340");
		assert_eq!(file["summary"]["nodes"], expected.len());

		let mem = Request {
			seed: Seed::Memory {
				address: "0x4000".into(),
				length: 8,
			},
			..register(209, 0, false, true)
		};
		index.export_slice(&out, mem, || false, |_| {}).unwrap();
		let file: Value = serde_json::from_slice(&fs::read(&out).unwrap()).unwrap();
		assert_eq!(file["nodes"][0]["step"], 209);
		assert_eq!(file["nodes"][1]["step"], 207);
		let summary = index
			.export_slice(&out, register(0, 0, true, true), || false, |_| {})
			.unwrap();
		assert_eq!(summary.stop.step, Some(211));
		let file: Value = serde_json::from_slice(&fs::read(&out).unwrap()).unwrap();
		assert_eq!(file["nodes"][0]["step"], 1);
		assert_eq!(file["nodes"].as_array().unwrap().last().unwrap()["step"], 210);
	}
}

#[test]
fn cancelling_during_export_and_invalid_origins_preserve_destination() {
	let dir = tempfile::tempdir().unwrap();
	let index = fixture(dir.path(), 0);
	let path = dir.path().join("existing.json");
	fs::write(&path, b"original").unwrap();
	let cancelled = Cell::new(false);
	assert!(
		index
			.export_slice(
				&path,
				register(208, 0, false, true),
				|| cancelled.get(),
				|_| cancelled.set(true)
			)
			.is_err()
	);
	assert!(
		index
			.export_slice(&path, register(999, 3, false, true), || false, |_| {})
			.is_err()
	);
	assert_eq!(fs::read(&path).unwrap(), b"original");
	assert_eq!(
		fs::read_dir(dir.path())
			.unwrap()
			.filter_map(|e| e.ok())
			.filter(|e| e.file_name().to_string_lossy().starts_with(".tmp"))
			.count(),
		0
	);
}

#[test]
fn exports_stop_at_resynchronization_and_do_not_treat_end_markers_as_executed_instructions() {
	let dir = tempfile::tempdir().unwrap();
	let index = fixture(dir.path(), 1);
	let path = dir.path().join("boundary.json");
	for (origin, forward, after, boundary) in [
		(99, true, true, 100),
		(101, false, false, 100),
		(210, true, true, 211),
		(213, true, false, 213),
		(213, false, true, 213),
	] {
		let summary = index
			.export_slice(&path, register(origin, 0, forward, after), || false, |_| {})
			.unwrap();
		assert_eq!(summary.stop.step, Some(boundary));
		assert_eq!(summary.progress.nodes, 0);
	}
}
