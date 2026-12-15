use cortex_core::format::{
	KTRACE_FILE_MAGIC, KTRACE_HEADER_SIZE, KTRACE_REC_FULL_REGS, KTRACE_REC_FUNC_RETURN, KTRACE_REC_MEM_SNAP,
};
use serde_json::Value;
use std::path::Path;
use std::process::Command;

pub fn fixture(path: &Path, threads: &[u32]) {
	let mut data = vec![0; KTRACE_HEADER_SIZE];
	data[..4].copy_from_slice(&KTRACE_FILE_MAGIC.to_le_bytes());
	data[4] = 1;
	data[16..24].copy_from_slice(&0x1000u64.to_le_bytes());
	data[24..32].copy_from_slice(&0x1000u64.to_le_bytes());
	for &tid in threads {
		for (step, (pc, insn, text)) in [
			(0x1000, 0x94000004u32, *b"root one"),
			(0x1010, 0x94000004, *b"child A!"),
			(0x1020, 0xd65f03c0, *b"nested!!"),
			(0x1014, 0xd65f03c0, *b"child B!"),
			(0x1004, 0x94000800, *b"root two"),
		].into_iter().enumerate() {
			let step = step as u64;
			let flags = match step {
				0 => KTRACE_REC_FULL_REGS,
				2 | 3 => KTRACE_REC_FUNC_RETURN,
				_ => 0,
			};
			let meta = |flags: u16| (1u64 << 32) | (u64::from(flags) << 16);
			let words = [step, pc, 0, u64::from(tid) | (u64::from(insn) << 32), meta(flags),
				step, 0x8000, 1, u64::from(tid) | (8 << 32), meta(KTRACE_REC_MEM_SNAP)];
			data.extend(words.into_iter().flat_map(u64::to_le_bytes));
			data.extend(text);
		}
	}
	std::fs::write(path, data).unwrap();
}

pub fn api(cmd: &str, input: &Path, args: &[&str]) -> Value {
	let output = Command::new(env!("CARGO_BIN_EXE_cortex"))
		.args(["--api", "1", cmd]).arg(input).args(args).output().unwrap();
	let value: Value = serde_json::from_slice(&output.stdout).unwrap();
	assert_eq!(output.status.success(), value["ok"], "{value}");
	value
}
