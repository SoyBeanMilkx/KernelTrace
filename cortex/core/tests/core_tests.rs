use cortex_core::arm64::flow::{FlowKind, classify_flow};
use cortex_core::arm64::mem::decode_mem_accesses;
use cortex_core::engine::reorder::ReorderQueue;
use cortex_core::engine::replay::ReplayEngine;
use cortex_core::format::ksym::{KsymTable, SymbolEntry};
use cortex_core::format::maps::ProcMaps;
use cortex_core::format::{KTRACE_REC_FULL_REGS, KTRACE_REG_COUNT, RawRecord};

fn make_regs() -> [u64; KTRACE_REG_COUNT] {
	[0u64; KTRACE_REG_COUNT]
}

#[test]
fn mem_decode_unsigned_offset_ldr_and_str() {
	let mut pre = make_regs();
	let mut post = make_regs();
	pre[28] = 0x0076_924b_7880;
	post[8] = 0x35ff_bd8b_47b2_9a4f;

	let accesses = decode_mem_accesses(0x1000, 0xf940_1788, &pre, Some(&post));
	assert_eq!(accesses.len(), 1);
	assert!(!accesses[0].is_write);
	assert_eq!(accesses[0].size, 8);
	assert_eq!(accesses[0].addr, 0x0076_924b_78a8);
	assert_eq!(accesses[0].value, 0x35ff_bd8b_47b2_9a4f);

	pre[31] = 0x007f_c701_b740;
	let st = decode_mem_accesses(0x1004, 0xf900_53ff, &pre, Some(&pre));
	assert_eq!(st.len(), 1);
	assert!(st[0].is_write);
	assert_eq!(st[0].size, 8);
	assert_eq!(st[0].addr, 0x007f_c701_b7e0);
	assert_eq!(st[0].value, 0);
}

#[test]
fn mem_decode_pair_and_reg_offset() {
	let mut pre = make_regs();
	pre[28] = 0x1111;
	pre[27] = 0x2222;
	pre[31] = 0x007f_c701_c4c0;
	let stp = decode_mem_accesses(0x1000, 0xa9ba_6ffc, &pre, Some(&pre));
	assert_eq!(stp.len(), 2);
	assert!(stp[0].is_write);
	assert_eq!(stp[0].addr, 0x007f_c701_c460);
	assert_eq!(stp[0].value, 0x1111);
	assert_eq!(stp[1].addr, 0x007f_c701_c468);
	assert_eq!(stp[1].value, 0x2222);

	let mut post = pre;
	pre[0] = 0x1000_0000;
	pre[3] = 0x40;
	post[9] = 0xdead_beef_cafe_babe;
	let ldr_reg = decode_mem_accesses(0x1008, 0xf863_6809, &pre, Some(&post));
	assert_eq!(ldr_reg.len(), 1);
	assert!(!ldr_reg[0].is_write);
	assert_eq!(ldr_reg[0].addr, 0x1000_0040);
	assert_eq!(ldr_reg[0].value, 0xdead_beef_cafe_babe);
}

#[test]
fn mem_decode_ordered_and_lse() {
	let mut pre = make_regs();
	let mut post = make_regs();
	pre[0] = 0x2000;
	post[1] = 0x42;
	let ldar = decode_mem_accesses(0x1000, 0xc8df_fc01, &pre, Some(&post));
	assert_eq!(ldar.len(), 1);
	assert!(!ldar[0].is_write);
	assert_eq!(ldar[0].size, 8);
	assert_eq!(ldar[0].addr, 0x2000);
	assert_eq!(ldar[0].value, 0x42);

	pre[1] = 10;
	post[2] = 5;
	let ldadd = decode_mem_accesses(0x1004, 0xf821_0002, &pre, Some(&post));
	assert_eq!(ldadd.len(), 2);
	assert!(!ldadd[0].is_write);
	assert_eq!(ldadd[0].value, 5);
	assert!(ldadd[1].is_write);
	assert_eq!(ldadd[1].value, 15);
}

#[test]
fn flow_classification() {
	assert_eq!(classify_flow(0x1000, 0x9400_0001), FlowKind::Normal);
	assert_eq!(classify_flow(0x1000, 0x9400_0004), FlowKind::CallDirect(0x1010));
	assert_eq!(classify_flow(0x1000, 0xd63f_0100), FlowKind::CallIndirect(8));
	assert_eq!(classify_flow(0x1000, 0xd65f_03c0), FlowKind::Return);
	assert_eq!(classify_flow(0x1000, 0xd400_0001), FlowKind::Svc(0));
}

#[test]
fn maps_and_ksym_resolution() {
	let maps = ProcMaps::parse(
		"76700aa000-76700ab000 r--p 00000000 00:00 0 /apex/com.android.runtime/lib64/bionic/libc.so\n\
		 7670102000-7670129000 r-xp 00058000 00:00 0 /apex/com.android.runtime/lib64/bionic/libc.so\n",
	);
	let entry = maps.find(0x7670102120).unwrap();
	assert_eq!(entry.basename, "libc.so");
	assert_eq!(maps.module_offset(entry, 0x7670102120), 0x58120);

	let table = KsymTable::from_entries(
		"libc.so".into(),
		vec![
			SymbolEntry {
				offset: 0x58100,
				size: 0x40,
				name: "memcpy".into(),
			},
			SymbolEntry {
				offset: 0x58200,
				size: 0x20,
				name: "strlen".into(),
			},
		],
	);
	let hit = table.lookup(0x58120).unwrap();
	assert_eq!(hit.name, "memcpy");
	assert_eq!(hit.in_sym_offset, 0x20);
	assert!(table.lookup(0x58160).is_none());
}

#[test]
fn reorder_and_replay_svc_and_deltas() {
	let mut r0 = RawRecord {
		timestamp: 200,
		pc: 0x1004,
		reg_mask: 1u64 << 0,
		tid: 7,
		insn: 0xd65f_03c0,
		cpu: 1,
		flags: 0,
		invocation_id: 1,
		reg_vals: [0u64; KTRACE_REG_COUNT],
		reg_count: 1,
	};
	r0.reg_vals[0] = 0;

	let mut r1 = RawRecord {
		timestamp: 100,
		pc: 0x1000,
		reg_mask: (1u64 << 0) | (1u64 << 8),
		tid: 7,
		insn: 0xd400_0001,
		cpu: 0,
		flags: KTRACE_REC_FULL_REGS,
		invocation_id: 1,
		reg_vals: [0u64; KTRACE_REG_COUNT],
		reg_count: 2,
	};
	r1.reg_vals[0] = 0x1234;
	r1.reg_vals[1] = 226;

	let mut rq = ReorderQueue::new(16);
	let mut replay = ReplayEngine::new(true);
	let mut steps = Vec::new();
	let mut on_rec = |rec: RawRecord| {
		if let Some(s) = replay.push(rec) {
			steps.push(s);
		}
		Ok(true)
	};
	rq.push(r0, &mut on_rec).unwrap();
	rq.push(r1, &mut on_rec).unwrap();
	rq.finish(&mut on_rec).unwrap();
	steps.extend(replay.flush());

	assert_eq!(steps.len(), 2);
	assert_eq!(steps[0].timestamp, 100);
	let svc = steps[0].svc.as_ref().unwrap();
	assert_eq!(svc.number, 226);
	assert_eq!(svc.name, "mprotect");
	assert_eq!(svc.args[0], 0x1234);
	assert_eq!(svc.ret, Some(0));
	assert_eq!(steps[0].deltas.len(), 1);
	assert_eq!(steps[0].deltas[0].name, "X0");
	assert_eq!(steps[0].deltas[0].before, 0x1234);
	assert_eq!(steps[0].deltas[0].after, 0);
}
