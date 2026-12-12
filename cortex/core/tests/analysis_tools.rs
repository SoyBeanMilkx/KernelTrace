use cortex_core::engine::{annotations::Edit, conditions::Query, index::TraceIndex, references};
use cortex_core::format::{
	KTRACE_FILE_MAGIC, KTRACE_REC_FULL_REGS, KTRACE_REC_MEM_SNAP, KTRACE_REG_COUNT, KtrHeader,
	KtrTrailer, RawRecord, writer::KtrWriter,
};
use cortex_core::{KtrFile, model::VaRange};
use serde_json::{Value, json};
use std::path::Path;

fn fixture(dir: &Path) -> TraceIndex {
	let path = dir.join("analysis.ktr");
	let header = KtrHeader {
		magic: KTRACE_FILE_MAGIC,
		version: 2,
		target_pid: 7,
		entry_pc: 0x1000,
		module_base: 0x1000,
		module_name: "analysis-test.so".into(),
		ranges: vec![VaRange {
			start: 0x1000,
			end: 0x2000,
		}],
	};
	let mut writer = KtrWriter::create(&path, &header).unwrap();
	let code = [
		(0x1000, 0x94000040),
		(0x1100, 0xf9000020),
		(0x1104, 0xf9400022),
		(0x1108, 0xf100001f),
		(0x110c, 0x54000041),
		(0x1114, 0xd65f03c0),
		(0x1004, 0x9400003f),
		(0x1100, 0xf9000020),
		(0x1104, 0xd65f03c0),
		(0x1008, 0xd503201f),
	];
	for tid in [7, 9] {
		let mut regs = [0; KTRACE_REG_COUNT];
		regs[0] = 0x1177;
		regs[1] = 0x400f;
		regs[32] = 0x20000000;
		for step in 0..if tid == 7 { 17411 } else { 10 } {
			let (pc, insn) = code.get(step).copied().unwrap_or((0x100c, 0xd503201f));
			writer
				.write_record(&RawRecord {
					pc,
					insn,
					tid,
					flags: if step == 0 { KTRACE_REC_FULL_REGS } else { 0 },
					timestamp: step as u64,
					cpu: 0,
					invocation_id: 1,
					reg_vals: regs,
					reg_mask: (1 << KTRACE_REG_COUNT) - 1,
					reg_count: KTRACE_REG_COUNT as u8,
				})
				.unwrap();
			if step == 0 {
				let mut bytes = [0; KTRACE_REG_COUNT];
				bytes[0] = 0xab;
				writer
					.write_record(&RawRecord {
						pc: 0x8000,
						insn: 1,
						tid,
						flags: KTRACE_REC_MEM_SNAP,
						timestamp: 0,
						cpu: 0,
						invocation_id: 1,
						reg_vals: bytes,
						reg_mask: 1,
						reg_count: 1,
					})
					.unwrap();
			}
			if step == 2 {
				regs[2] = regs[0];
			}
		}
	}
	writer.finish_with_trailer(&KtrTrailer::default()).unwrap();
	let index = TraceIndex::new(KtrFile::open(&path).unwrap());
	index.build_in(dir);
	assert!(index.status().error.is_none());
	index
}

fn query(memory: Value, register: Value, call: Option<u32>) -> Query {
	serde_json::from_value(
		json!({"tid":7,"start":0,"end":17410,"call":call,"memory":memory,"register":register}),
	)
	.unwrap()
}

#[test]
fn queries_use_recorded_registers_overlapping_accesses_and_invocation_scope() {
	let dir = tempfile::tempdir().unwrap();
	let index = fixture(dir.path());
	let history = index
		.references(
			7,
			references::Query::Memory {
				address: "0x8000".into(),
				length: 1,
				access: references::Access::Snapshot,
			},
			None,
		)
		.unwrap();
	assert_eq!(history.hits[0].step, 0);
	let snapshot_address = json!({"address":"8000","length":1,"access":"any"});
	assert!(
		index
			.condition_page(query(snapshot_address, Value::Null, None), 0, 1)
			.unwrap()
			.hits
			.is_empty()
	);
	let memory = json!({"address":"0x4010","length":1,"access":"write","byte":true,"value":"11"});
	let page = index
		.condition_page(query(memory.clone(), Value::Null, None), 0, 1)
		.unwrap();
	assert_eq!(page.hits.len(), 1);
	let first = &page.hits[0];
	assert_eq!(
		(
			first.step,
			first.address.as_deref(),
			first.size,
			first.call,
			first.write
		),
		(1, Some("0x4010"), 1, 1, true)
	);
	let next = index
		.condition_page(
			query(memory.clone(), Value::Null, None),
			page.next.unwrap(),
			2,
		)
		.unwrap();
	assert_eq!(next.hits[0].step, 7);
	assert!(next.next.is_none());
	let mut wrong_byte = memory.clone();
	wrong_byte["value"] = json!("77");
	assert!(
		index
			.condition_page(query(wrong_byte, Value::Null, None), 0, 3)
			.unwrap()
			.hits
			.is_empty()
	);
	assert!(
		index
			.condition_page(query(memory.clone(), Value::Null, Some(0)), 0, 10)
			.unwrap()
			.hits
			.is_empty()
	);
	assert_eq!(
		index
			.condition_page(query(memory, Value::Null, Some(2)), 0, 10)
			.unwrap()
			.hits[0]
			.step,
		7
	);
	let read = json!({"address":"0x400f","length":8,"access":"read","value":"1177","byte":false});
	let changed = json!({"index":2,"value":"1177","changed_to":true});
	let page = index
		.condition_page(query(read, changed, None), 0, 64)
		.unwrap();
	assert_eq!(
		page.hits.iter().map(|h| h.step).collect::<Vec<_>>(),
		vec![2]
	);
	assert!(!page.hits[0].write);
	let stable = json!({"index":2,"value":"1177"});
	assert_eq!(
		index
			.condition_page(query(Value::Null, stable, None), 0, 1)
			.unwrap()
			.hits[0]
			.step,
		3
	);
	let missing = json!({"index":0,"value":"78"});
	let page = index
		.condition_page(query(Value::Null, missing.clone(), None), 0, 1)
		.unwrap();
	assert!(page.hits.is_empty());
	let cursor = page.next.unwrap();
	assert!(cursor > 0 && cursor < 17410);
	assert!(
		index
			.condition_page(query(Value::Null, missing, None), cursor, 1)
			.unwrap()
			.next
			.is_none()
	);
	assert!(
		index
			.condition_page(
				query(
					json!({"address":"ffffffffffffffff","length":2,"access":"any"}),
					Value::Null,
					None
				),
				0,
				1
			)
			.is_err()
	);
	let definition = index
		.references(
			7,
			references::Query::Register {
				step: 4,
				register: 32,
				source: true,
				after: false,
			},
			None,
		)
		.unwrap();
	assert_eq!(definition.hits[0].step, 3);
}

#[test]
fn annotations_survive_save_as_reopen_and_conflicting_edits() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("annotated.atr");
	let copy = dir.path().join("copy.atr");
	let raw = fixture(dir.path());
	let mark = |tid, note: &str| Edit::Mark {
		tid,
		step: 2,
		bookmark: !note.is_empty(),
		note: note.into(),
	};
	let rename = |name: &str| Edit::Rename {
		tid: 7,
		call: 1,
		name: name.into(),
	};
	raw.edit_notebook(0, mark(7, "first")).unwrap();
	raw.edit_notebook(1, mark(9, "第二线程")).unwrap();
	raw.edit_notebook(2, rename("load buffer")).unwrap();
	assert_eq!(
		raw.search_calls(7, "LOAD BUFFER", false, 0, 10, None)
			.unwrap()
			.count,
		2
	);
	assert_eq!(
		raw.search_calls(9, "load buffer", false, 0, 10, None)
			.unwrap()
			.count,
		2
	);
	raw.store_control_flow(7, 1, 1, "graph".into()).unwrap();
	raw.save_atr(&path).unwrap();
	let open = |p: &Path| {
		let index = TraceIndex::open_atr(p).unwrap();
		index.build_in(dir.path());
		index
	};
	let a = open(&path);
	let other = open(&path);
	let notes = a.notebook().unwrap();
	assert_eq!(notes.revision, 3);
	assert_eq!(
		(notes.marks[0].call, notes.marks[1].note.as_str()),
		(1, "第二线程")
	);
	assert_eq!(notes.aliases.len(), 1);
	other.notebook().unwrap();
	a.edit_notebook(3, mark(7, "updated")).unwrap();
	assert!(other.edit_notebook(3, mark(9, "stale")).is_err());
	assert_eq!(other.notebook().unwrap().marks[0].note, "updated");
	other.edit_notebook(4, mark(9, "")).unwrap();
	other.save_atr(&copy).unwrap();
	let restored = open(&copy);
	let notes = restored.notebook().unwrap();
	assert_eq!(notes.marks.len(), 1);
	assert_eq!(notes.aliases[0].name, "load buffer");
	assert_eq!(
		restored.saved_control_flow(7, 1, 1).unwrap().as_deref(),
		Some("graph")
	);
	let result = restored
		.condition_page(
			query(Value::Null, json!({"index":0,"value":"1177"}), Some(2)),
			0,
			1,
		)
		.unwrap();
	assert_eq!(result.hits[0].function, "load buffer");
	restored.edit_notebook(5, rename("")).unwrap();
	assert_eq!(
		restored
			.search_calls(7, "load buffer", false, 0, 10, None)
			.unwrap()
			.count,
		0
	);
	assert!(open(&copy).notebook().unwrap().aliases.is_empty());
	assert_eq!(open(&path).notebook().unwrap().aliases.len(), 1);
}
