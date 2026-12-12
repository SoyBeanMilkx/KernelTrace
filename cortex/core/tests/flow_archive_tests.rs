use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use cortex_core::KtrFile;
use cortex_core::engine::index::TraceIndex;
use cortex_core::format::{
	KTRACE_FILE_MAGIC, KTRACE_REC_FULL_REGS, KTRACE_REG_COUNT, KtrHeader, KtrTrailer, RawRecord,
	writer::KtrWriter,
};

fn fixture(dir: &Path) -> TraceIndex {
	let path = dir.join("sample.ktr");
	let mut writer = KtrWriter::create(
		&path,
		&KtrHeader {
			magic: KTRACE_FILE_MAGIC,
			version: 2,
			target_pid: 7,
			entry_pc: 0x1000,
			module_base: 0x1000,
			module_name: "sample.so".into(),
			ranges: vec![],
		},
	)
	.unwrap();
	for tid in [7, 8] {
		writer
			.write_record(&RawRecord {
				pc: 0x1000,
				insn: 0xd503201f,
				tid,
				flags: KTRACE_REC_FULL_REGS,
				timestamp: 1,
				cpu: 0,
				invocation_id: 1,
				reg_vals: [0; KTRACE_REG_COUNT],
				reg_mask: (1 << KTRACE_REG_COUNT) - 1,
				reg_count: KTRACE_REG_COUNT as u8,
			})
			.unwrap();
	}
	writer.finish_with_trailer(&KtrTrailer::default()).unwrap();
	let index = TraceIndex::new(KtrFile::open(&path).unwrap());
	index.build_in(dir);
	index
}

fn reopen(path: &Path) -> TraceIndex {
	let index = TraceIndex::open_atr(path).unwrap();
	index.build_in(path.parent().unwrap());
	assert!(index.status().error.is_none());
	index
}

#[test]
fn computed_and_restored_graphs_survive_save_as_and_updates_to_the_open_archive() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("analysis.atr");
	let copy = dir.path().join("copy.atr");
	let raw = fixture(dir.path());
	raw.store_control_flow(7, 0, 1, "first".into()).unwrap();
	raw.save_atr(&path).unwrap();
	let a = reopen(&path);
	let b = reopen(&path);
	assert_eq!(
		a.saved_control_flow(7, 0, 1).unwrap().as_deref(),
		Some("first")
	);
	assert!(a.saved_control_flow(8, 0, 1).unwrap().is_none());
	assert!(a.saved_control_flow(7, 0, 2).unwrap().is_none());
	std::thread::scope(|scope| {
		scope.spawn(|| a.store_control_flow(8, 0, 1, "second".into()).unwrap());
		scope.spawn(|| b.store_control_flow(7, 0, 2, "new version".into()).unwrap());
	});
	b.save_atr(&copy).unwrap();
	let next = reopen(&copy);
	assert_eq!(
		next.saved_control_flow(8, 0, 1).unwrap().as_deref(),
		Some("second")
	);
	assert_eq!(
		next.saved_control_flow(7, 0, 2).unwrap().as_deref(),
		Some("new version")
	);
	a.save_atr(&path).unwrap();
	a.store_control_flow(7, 0, 1, "updated".into()).unwrap();
	assert_eq!(
		reopen(&path)
			.saved_control_flow(7, 0, 1)
			.unwrap()
			.as_deref(),
		Some("updated")
	);
	assert!(b.store_control_flow(7, 0, 1, "staged".into()).is_err());
	assert!(b.save_atr(&path).is_err());
	b.save_atr(&copy).unwrap();
	assert_eq!(
		reopen(&copy)
			.saved_control_flow(7, 0, 1)
			.unwrap()
			.as_deref(),
		Some("staged")
	);
	assert_eq!(reopen(&path).steps(7, 0).unwrap()[0].pc, 0x1000);
}

#[test]
fn interrupted_append_preserves_the_trace_and_previously_committed_graphs() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("legacy.atr");
	fixture(dir.path()).save_atr(&path).unwrap();
	let base = fs::read(&path).unwrap();
	let index = reopen(&path);
	index
		.store_control_flow(7, 0, 1, "committed".into())
		.unwrap();
	let first = fs::read(&path).unwrap();
	assert!(first.starts_with(&base));
	assert_eq!(&first[first.len() - 24..], &base[base.len() - 24..]);
	index
		.store_control_flow(8, 0, 1, "interrupted".into())
		.unwrap();
	drop(index);
	let both = fs::read(&path).unwrap();
	for cut in [1, 18, 30, both.len() - first.len() - 1] {
		fs::write(&path, &both[..first.len() + cut]).unwrap();
		let index = reopen(&path);
		assert_eq!(
			index.saved_control_flow(7, 0, 1).unwrap().as_deref(),
			Some("committed")
		);
		assert!(index.saved_control_flow(8, 0, 1).unwrap().is_none());
		index
			.store_control_flow(8, 0, 1, "repaired".into())
			.unwrap();
		assert_eq!(
			reopen(&path)
				.saved_control_flow(8, 0, 1)
				.unwrap()
				.as_deref(),
			Some("repaired")
		);
	}
	fs::write(&path, base).unwrap();
	OpenOptions::new()
		.append(true)
		.open(&path)
		.unwrap()
		.write_all(b"ATRGR")
		.unwrap();
	assert!(reopen(&path).saved_control_flow(7, 0, 1).unwrap().is_none());
}
