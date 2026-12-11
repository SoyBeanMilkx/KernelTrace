use cortex_core::KtrFile;
use cortex_core::engine::index::TraceIndex;
use cortex_core::engine::inspection::Target;
use cortex_core::format::ksym::{KT_KSYM_MAGIC, KT_KSYM_VERSION};
use cortex_core::format::writer::KtrWriter;
use cortex_core::format::{
	KTRACE_FILE_MAGIC, KTRACE_REC_EXT_RETURN, KTRACE_REC_FULL_REGS, KTRACE_REC_MEM_SNAP,
	KTRACE_REG_COUNT, KtrHeader, KtrTrailer, RawRecord,
};
use cortex_core::model::VaRange;

#[test]
fn jni_dispatch_is_named_by_interface_and_slot_at_the_call_site() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("jni.ktr");
	let header = KtrHeader {
		magic: KTRACE_FILE_MAGIC,
		version: 2,
		target_pid: 7,
		module_base: 0x1000,
		entry_pc: 0x1000,
		module_name: "test.so".into(),
		ranges: vec![VaRange {
			start: 0x1000,
			end: 0x2000,
		}],
	};
	let mut writer = KtrWriter::create(&path, &header).unwrap();
	let mut step = 0;
	let mut emit = |insn, regs| {
		writer
			.write_record(&RawRecord {
				timestamp: step,
				pc: 0x1000 + 4 * step,
				reg_mask: (1 << KTRACE_REG_COUNT) - 1,
				tid: 7,
				insn,
				cpu: 0,
				flags: KTRACE_REC_FULL_REGS,
				invocation_id: 1,
				reg_vals: regs,
				reg_count: KTRACE_REG_COUNT as u8,
			})
			.unwrap();
		step += 1;
	};
	let mut regs = [0; KTRACE_REG_COUNT];
	let class_name = 0xb400_0000_0000_c130;
	for (addr, word) in [
		(class_name, u64::from_le_bytes(*b"pkg/Foo\0")),
		(0xc010, u64::from_le_bytes(*b"decode\0\0")),
		(0xc020, u64::from_le_bytes(*b"([B)I\0\0\0")),
		(0xc100, 0xc010),
		(0xc108, 0xc020),
		(0xc110, 0x1530),
	] {
		regs[6] = addr;
		regs[7] = word;
		emit(0xf90000c7, regs); // str x7, [x6]
	}
	let (vm, env) = (0xa100, 0xa200);
	regs[1] = 0xb000;
	regs[2] = 0x10006;
	for (receiver, table, slot, target) in [
		(vm, 0x5000, 6, 0x8100),     // GetEnv
		(env, 0x5800, 6, 0x8200),    // FindClass, same slot as GetEnv
		(env, 0x5800, 215, 0x8300),  // RegisterNatives
		(0xa300, 0x6200, 6, 0x8200), // unrelated table, same FindClass target
		(env, 0x5800, 3, 0x8300),    // reserved slot of the known table
	] {
		if receiver == env && slot == 6 {
			regs[1] = class_name;
		}
		if slot == 215 {
			regs[1] = 0xface;
			regs[2] = 0xc100;
			regs[3] = 17;
		}
		regs[0] = receiver;
		emit(0xf9400008, regs); // ldr x8, [x0]
		regs[8] = table;
		emit(0xf9400108 | (slot << 10), regs); // ldr x8, [x8, #slot*8]
		regs[8] = target;
		emit(0xaa0803e9, regs); // mov x9, x8
		regs[9] = target;
		emit(0xd63f0120, regs); // blr x9
		regs[0] = 0;
		if receiver == vm {
			emit(0xf9400034, regs); // ldr x20, [x1]
			regs[20] = env;
		}
		emit(0xd503201f, regs);
	}
	// The slot address and target also match when an unrelated base register
	// addresses the same memory. Only the register loaded from the handle counts.
	regs[0] = env;
	emit(0xf9400008, regs); // ldr x8, [x0]
	regs[8] = 0x5800;
	emit(0xd28b040a, regs); // movz x10, #0x5820
	regs[10] = 0x5820;
	emit(0xf9400948, regs); // ldr x8, [x10, #16]
	regs[8] = 0x8200;
	emit(0xd63f0100, regs); // blr x8
	emit(0xd503201f, regs);
	regs[6] = class_name;
	regs[7] = u64::from_le_bytes(*b"new/Foo\0");
	emit(0xf90000c7, regs);
	regs[0] = (-100i64) as u64;
	regs[1] = class_name;
	regs[2] = 0x80000;
	regs[3] = 0;
	regs[8] = 56;
	emit(0xd4000001, regs);
	regs[0] = (-2i64) as u64;
	emit(0xd503201f, regs);
	let syscall_step = step - 2;
	writer.finish_with_trailer(&KtrTrailer {
		maps_raw: Some("5000-7000 r--p 00000000 00:00 0 /test/libart.so\n8000-a000 r-xp 00003000 00:00 0 /test/libart.so\n".into()),
		..Default::default()
	}).unwrap();

	let verify = |index: &TraceIndex| {
		index.build();
		assert!(index.status().error.is_none());
		let calls = index.graph_calls(7, 1, 6, 1, false).unwrap();
		assert_eq!(calls.len(), 6);
		for (call, name) in calls.iter().zip([
			"JavaVM::GetEnv",
			"JNIEnv::FindClass",
			"JNIEnv::RegisterNatives",
		]) {
			let query = name.rsplit("::").next().unwrap();
			let results = index.search_calls(7, query, false, 0, 1, None).unwrap();
			assert_eq!(results.count, 1);
			assert_eq!(results.rows[0].id, call.node.id);
			assert_eq!(call.node.name, name);
			let row = index.rows(7, call.node.start_step, 1, None).unwrap();
			assert_eq!(row[0].call_target.as_deref(), Some(name));
		}
		let find = index.inspect(7, Target::Call(calls[1].node.id), 0).unwrap();
		assert_eq!(find.arguments[1].value.text, "\"pkg/Foo\"");
		assert_eq!(
			find.arguments[1].value.raw.as_deref(),
			Some("0xb40000000000c130")
		);
		let registration = Target::Call(calls[2].node.id);
		let details = index.inspect(7, registration, 0).unwrap();
		assert_eq!((details.method_count, details.methods.len()), (17, 16));
		assert_eq!(details.methods[0].name.text, "\"decode\"");
		assert_eq!(details.methods[0].signature.text, "\"([B)I\"");
		assert_eq!(details.methods[0].function.text, "test.so+0x530");
		assert_eq!(details.methods[1].name.text, "Not recorded");
		assert_eq!(details.result.text, "JNI_OK (0)");
		let tail = index.inspect(7, registration, 16).unwrap();
		assert_eq!((tail.methods.len(), tail.methods[0].index), (1, 16));
		let svc = index.inspect(7, Target::Svc(syscall_step), 0).unwrap();
		assert_eq!(svc.arguments[0].value.text, "AT_FDCWD");
		assert_eq!(svc.arguments[1].value.text, "\"new/Foo\"");
		assert_eq!(svc.arguments[2].value.text, "O_RDONLY | O_CLOEXEC");
		assert_eq!(svc.result.text, "-2 ENOENT");
		assert!(index.inspect(7, Target::Svc(syscall_step - 1), 0).is_err());
		assert_eq!(calls[3].node.target_va, calls[1].node.target_va);
		assert!(
			calls[3..]
				.iter()
				.all(|call| call.node.name.starts_with("libart.so!+"))
		);
	};
	let index = TraceIndex::new(KtrFile::open(&path).unwrap());
	verify(&index);
	let archive = dir.path().join("jni.atr");
	index.save_atr(&archive).unwrap();
	std::fs::remove_file(&path).unwrap();
	verify(&TraceIndex::open_atr(&archive).unwrap());
}

fn snap_record(tid: u32, timestamp: u64, inv: u32, va: u64, bytes: &[u8]) -> RawRecord {
	let words = bytes.len().div_ceil(8);
	let mut reg_vals = [0u64; KTRACE_REG_COUNT];
	for (i, &b) in bytes.iter().enumerate() {
		reg_vals[i / 8] |= u64::from(b) << ((i % 8) * 8);
	}
	RawRecord {
		timestamp,
		pc: va,
		reg_mask: (1u64 << words) - 1,
		tid,
		insn: bytes.len() as u32,
		cpu: 0,
		flags: KTRACE_REC_MEM_SNAP,
		invocation_id: inv,
		reg_vals,
		reg_count: words as u8,
	}
}

fn encode_ksym_blob(so_name: &str, entries: &[(u32, u32, &str)]) -> Vec<u8> {
	let mut strtab = Vec::new();
	let mut name_offs = Vec::with_capacity(entries.len());
	for &(_, _, name) in entries {
		name_offs.push(strtab.len() as u32);
		strtab.extend_from_slice(name.as_bytes());
		strtab.push(0);
	}
	let mut blob = vec![0u8; 96 + entries.len() * 16 + strtab.len()];
	blob[0x00..0x04].copy_from_slice(&KT_KSYM_MAGIC.to_le_bytes());
	blob[0x04..0x08].copy_from_slice(&KT_KSYM_VERSION.to_le_bytes());
	blob[0x18..0x1c].copy_from_slice(&(entries.len() as u32).to_le_bytes());
	blob[0x1c..0x20].copy_from_slice(&(strtab.len() as u32).to_le_bytes());
	let n = so_name.len().min(63);
	blob[0x20..0x20 + n].copy_from_slice(&so_name.as_bytes()[..n]);
	for (i, &(offset, size, _)) in entries.iter().enumerate() {
		let base = 96 + i * 16;
		blob[base..base + 4].copy_from_slice(&offset.to_le_bytes());
		blob[base + 4..base + 8].copy_from_slice(&size.to_le_bytes());
		blob[base + 8..base + 12].copy_from_slice(&name_offs[i].to_le_bytes());
	}
	let str_off = 96 + entries.len() * 16;
	blob[str_off..str_off + strtab.len()].copy_from_slice(&strtab);
	blob
}

fn minimal_elf_with_rodata(ro_vaddr: u64, ro_bytes: &[u8]) -> Vec<u8> {
	let mut data = vec![0u8; 0x2000];
	data[0..4].copy_from_slice(b"\x7fELF");
	data[4] = 2;
	data[5] = 1;
	data[6] = 1;
	data[16..18].copy_from_slice(&3u16.to_le_bytes());
	data[18..20].copy_from_slice(&183u16.to_le_bytes());
	data[20..24].copy_from_slice(&1u32.to_le_bytes());
	data[32..40].copy_from_slice(&64u64.to_le_bytes());
	data[52..54].copy_from_slice(&64u16.to_le_bytes());
	data[54..56].copy_from_slice(&56u16.to_le_bytes());
	data[56..58].copy_from_slice(&1u16.to_le_bytes());

	let ph = 64;
	data[ph..ph + 4].copy_from_slice(&1u32.to_le_bytes());
	data[ph + 4..ph + 8].copy_from_slice(&4u32.to_le_bytes());
	data[ph + 8..ph + 16].copy_from_slice(&0x1000u64.to_le_bytes());
	data[ph + 16..ph + 24].copy_from_slice(&ro_vaddr.to_le_bytes());
	data[ph + 24..ph + 32].copy_from_slice(&ro_vaddr.to_le_bytes());
	data[ph + 32..ph + 40].copy_from_slice(&(ro_bytes.len() as u64).to_le_bytes());
	data[ph + 40..ph + 48].copy_from_slice(&(ro_bytes.len() as u64).to_le_bytes());
	data[ph + 48..ph + 56].copy_from_slice(&0x1000u64.to_le_bytes());

	data[0x1000..0x1000 + ro_bytes.len()].copy_from_slice(ro_bytes);
	data
}

#[test]
fn mem_snap_resolves_libc_jni_svc_and_survives_atr() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("snap.ktr");
	let base = 0x1000u64;
	let header = KtrHeader {
		magic: KTRACE_FILE_MAGIC,
		version: 2,
		target_pid: 9,
		module_base: base,
		entry_pc: base,
		module_name: "test.so".into(),
		ranges: vec![VaRange {
			start: base,
			end: base + 0x1000,
		}],
	};
	let mut writer = KtrWriter::create(&path, &header).unwrap();
	let mut ts = 10u64;
	let mut step = 0u64;
	let emit = |w: &mut KtrWriter, ts: &mut u64, step: &mut u64, insn: u32, flags: u16, regs: [u64; KTRACE_REG_COUNT]| {
		let cur = *step;
		w.write_record(&RawRecord {
			timestamp: *ts,
			pc: base + 4 * cur,
			reg_mask: (1 << KTRACE_REG_COUNT) - 1,
			tid: 9,
			insn,
			cpu: 0,
			flags: KTRACE_REC_FULL_REGS | flags,
			invocation_id: 1,
			reg_vals: regs,
			reg_count: KTRACE_REG_COUNT as u8,
		})
		.unwrap();
		*ts += 10;
		*step += 1;
		cur
	};

	let mut regs = [0u64; KTRACE_REG_COUNT];
	let fopen_va = 0x7000_0100u64;
	let path_va = 0xb400_0000_0002_0000u64;
	let mode_va = 0x0002_0100u64;
	regs[0] = path_va;
	regs[1] = mode_va;
	regs[9] = fopen_va;
	emit(&mut writer, &mut ts, &mut step, 0xd63f_0120, 0, regs);
	writer
		.write_record(&snap_record(9, ts - 5, 1, path_va, b"/proc/self/maps\0"))
		.unwrap();
	writer
		.write_record(&snap_record(9, ts - 4, 1, mode_va, b"r\0"))
		.unwrap();

	regs[0] = 0x7777;
	emit(&mut writer, &mut ts, &mut step, 0xd503_201f, KTRACE_REC_EXT_RETURN, regs);

	let (vm, env, vm_vt, env_vt) = (0xa100u64, 0xa200u64, 0x5000u64, 0x5800u64);
	let (get_env, find_class, get_utf, reg_natives) = (0x8100u64, 0x8200u64, 0x8300u64, 0x8400u64);
	let cls_name = 0xb400_0000_0003_0000u64;
	let utf_ret = 0xb400_0000_0003_0200u64;
	let tbl_va = 0x0003_0400u64;
	let m_name = 0x0003_0500u64;
	let m_sig = 0x0003_0540u64;

	regs[0] = vm;
	regs[1] = 0xb000;
	regs[2] = 0x10006;
	emit(&mut writer, &mut ts, &mut step, 0xf940_0008, 0, regs);
	regs[8] = vm_vt;
	emit(&mut writer, &mut ts, &mut step, 0xf940_0108 | (6 << 10), 0, regs);
	regs[8] = get_env;
	emit(&mut writer, &mut ts, &mut step, 0xd63f_0100, 0, regs);
	regs[0] = 0;
	emit(&mut writer, &mut ts, &mut step, 0xf940_0034, KTRACE_REC_EXT_RETURN, regs);
	regs[20] = env;
	emit(&mut writer, &mut ts, &mut step, 0xd503_201f, 0, regs);

	regs[0] = env;
	regs[1] = cls_name;
	emit(&mut writer, &mut ts, &mut step, 0xf940_0008, 0, regs);
	regs[8] = env_vt;
	emit(&mut writer, &mut ts, &mut step, 0xf940_0108 | (6 << 10), 0, regs);
	regs[8] = find_class;
	emit(&mut writer, &mut ts, &mut step, 0xd63f_0100, 0, regs);
	writer
		.write_record(&snap_record(9, ts - 5, 1, cls_name, b"com/demo/Target\0"))
		.unwrap();
	regs[0] = 0x2001;
	emit(&mut writer, &mut ts, &mut step, 0xd503_201f, KTRACE_REC_EXT_RETURN, regs);

	regs[0] = env;
	regs[1] = 0x2002;
	regs[2] = 0;
	emit(&mut writer, &mut ts, &mut step, 0xf940_0008, 0, regs);
	regs[8] = env_vt;
	emit(&mut writer, &mut ts, &mut step, 0xf940_0108 | (169 << 10), 0, regs);
	regs[8] = get_utf;
	emit(&mut writer, &mut ts, &mut step, 0xd63f_0100, 0, regs);

	regs[0] = utf_ret;
	regs[1] = 0x2001;
	regs[2] = tbl_va;
	regs[3] = 1;
	regs[9] = reg_natives;
	emit(&mut writer, &mut ts, &mut step, 0xd503_201f, KTRACE_REC_EXT_RETURN, regs);
	writer
		.write_record(&snap_record(9, ts - 5, 1, utf_ret, b"secret_token\0"))
		.unwrap();
	regs[0] = env;
	emit(&mut writer, &mut ts, &mut step, 0xf940_0008, 0, regs);
	regs[8] = env_vt;
	emit(&mut writer, &mut ts, &mut step, 0xf940_0108 | (215 << 10), 0, regs);
	regs[8] = reg_natives;
	emit(&mut writer, &mut ts, &mut step, 0xd63f_0100, 0, regs);
	let mut entry = [0u8; 24];
	entry[0..8].copy_from_slice(&m_name.to_le_bytes());
	entry[8..16].copy_from_slice(&m_sig.to_le_bytes());
	entry[16..24].copy_from_slice(&(base + 0x440).to_le_bytes());
	writer
		.write_record(&snap_record(9, ts - 5, 1, tbl_va, &entry))
		.unwrap();
	writer
		.write_record(&snap_record(9, ts - 4, 1, m_name, b"verify\0"))
		.unwrap();
	writer
		.write_record(&snap_record(9, ts - 3, 1, m_sig, b"(Ljava/lang/String;)Z\0"))
		.unwrap();
	regs[0] = 0;
	emit(&mut writer, &mut ts, &mut step, 0xd503_201f, KTRACE_REC_EXT_RETURN, regs);

	let rl_path = 0x0004_0000u64;
	let rl_buf = 0x0004_0100u64;
	regs[0] = (-100i64) as u64;
	regs[1] = rl_path;
	regs[2] = rl_buf;
	regs[3] = 128;
	regs[8] = 78;
	let rl_step = emit(&mut writer, &mut ts, &mut step, 0xd400_0001, 0, regs);
	writer
		.write_record(&snap_record(9, ts - 5, 1, rl_path, b"/proc/self/exe\0"))
		.unwrap();
	regs[0] = 25;
	emit(&mut writer, &mut ts, &mut step, 0xd503_201f, 0, regs);
	writer
		.write_record(&snap_record(
			9,
			ts - 5,
			1,
			rl_buf,
			b"/system/bin/app_process64STALE_GARBAGE",
		))
		.unwrap();

	let blob = encode_ksym_blob("libc.so", &[(0x100, 0x40, "fopen")]);
	writer
		.finish_with_trailer(&KtrTrailer {
			maps_raw: Some(
				"5000-7000 r--p 00000000 00:00 0 /test/libart.so\n\
				 8000-a000 r-xp 00003000 00:00 0 /test/libart.so\n\
				 70000000-70010000 r-xp 00000000 00:00 0 /apex/libc.so\n"
					.into(),
			),
			raw_sym_blobs: vec![blob],
			..Default::default()
		})
		.unwrap();

	let verify = |index: &TraceIndex| {
		index.build();
		assert!(index.status().error.is_none());
		let calls = index.graph_calls(9, 1, 10, 1, false).unwrap();
		assert_eq!(calls.len(), 5);

		let fopen_detail = index.inspect(9, Target::Call(calls[0].node.id), 0).unwrap();
		assert_eq!(fopen_detail.arguments[0].value.text, "\"/proc/self/maps\"");
		assert_eq!(fopen_detail.arguments[1].value.text, "\"r\"");

		let find_detail = index.inspect(9, Target::Call(calls[2].node.id), 0).unwrap();
		assert_eq!(find_detail.arguments[1].value.text, "\"com/demo/Target\"");

		let utf_detail = index.inspect(9, Target::Call(calls[3].node.id), 0).unwrap();
		assert_eq!(utf_detail.result.text, "\"secret_token\"");

		let reg_detail = index.inspect(9, Target::Call(calls[4].node.id), 0).unwrap();
		assert_eq!(reg_detail.method_count, 1);
		assert_eq!(reg_detail.methods[0].name.text, "\"verify\"");
		assert_eq!(
			reg_detail.methods[0].signature.text,
			"\"(Ljava/lang/String;)Z\""
		);
		assert_eq!(reg_detail.methods[0].function.text, "test.so+0x440");

		let svc_detail = index.inspect(9, Target::Svc(rl_step), 0).unwrap();
		assert_eq!(svc_detail.arguments[1].value.text, "\"/proc/self/exe\"");
		assert_eq!(
			svc_detail.arguments[2].value.text,
			"\"/system/bin/app_process64\""
		);
		assert_eq!(svc_detail.result.text, "25");

		let (found, _) = index.string_page("com/demo/Target", 0, 10).unwrap();
		assert!(found >= 1);
	};

	let index = TraceIndex::new(KtrFile::open(&path).unwrap());
	verify(&index);

	let mut streamed = Vec::new();
	cortex_core::stream_decode(
		&KtrFile::open(&path).unwrap(),
		&cortex_core::DecodeOptions {
			tid: Some(9),
			..Default::default()
		},
		|s| {
			streamed.push(s);
			Ok(true)
		},
	)
	.unwrap();
	let indexed = index.steps(9, 0).unwrap();
	assert_eq!(indexed.len(), streamed.len());
	for (a, b) in indexed.iter().zip(&streamed) {
		assert_eq!(a.pc, b.pc);
		assert_eq!(format!("{:?}", a.mem), format!("{:?}", b.mem));
	}

	let atr = dir.path().join("snap.atr");
	index.save_atr(&atr).unwrap();
	std::fs::remove_file(&path).unwrap();
	verify(&TraceIndex::open_atr(&atr).unwrap());
}

#[test]
fn static_so_rodata_fallback_resolves_constants_and_survives_atr() {
	let dir = tempfile::tempdir().unwrap();
	let ktr_path = dir.path().join("rodata.ktr");
	let so_path = dir.path().join("libdemo.so");
	let ro_blob = b"/etc/hosts\0rb\0";
	std::fs::write(&so_path, minimal_elf_with_rodata(0x2000, ro_blob)).unwrap();

	let base = 0x7000_0000u64;
	let header = KtrHeader {
		magic: KTRACE_FILE_MAGIC,
		version: 2,
		target_pid: 3,
		module_base: base,
		entry_pc: base,
		module_name: "libdemo.so".into(),
		ranges: vec![VaRange {
			start: base,
			end: base + 0x1000,
		}],
	};
	let mut writer = KtrWriter::create(&ktr_path, &header).unwrap();
	let mut regs = [0u64; KTRACE_REG_COUNT];
	regs[0] = base;
	regs[1] = base + 11;
	regs[9] = 0x8000_0100;
	writer
		.write_record(&RawRecord {
			timestamp: 1,
			pc: base,
			reg_mask: (1 << KTRACE_REG_COUNT) - 1,
			tid: 3,
			insn: 0xd63f_0120,
			cpu: 0,
			flags: KTRACE_REC_FULL_REGS,
			invocation_id: 1,
			reg_vals: regs,
			reg_count: KTRACE_REG_COUNT as u8,
		})
		.unwrap();
	regs[0] = 0x9999;
	writer
		.write_record(&RawRecord {
			timestamp: 2,
			pc: base + 4,
			reg_mask: (1 << KTRACE_REG_COUNT) - 1,
			tid: 3,
			insn: 0xd503_201f,
			cpu: 0,
			flags: KTRACE_REC_FULL_REGS | KTRACE_REC_EXT_RETURN,
			invocation_id: 1,
			reg_vals: regs,
			reg_count: KTRACE_REG_COUNT as u8,
		})
		.unwrap();

	let blob = encode_ksym_blob("libc.so", &[(0x100, 0x40, "fopen")]);
	writer
		.finish_with_trailer(&KtrTrailer {
			maps_raw: Some("80000000-80010000 r-xp 00000000 00:00 0 /apex/libc.so\n".into()),
			raw_sym_blobs: vec![blob],
			..Default::default()
		})
		.unwrap();

	let verify = |index: &TraceIndex| {
		index.build();
		assert!(index.status().error.is_none());
		let (hits, rows) = index.so_string_page("/etc/", 0, 1).unwrap().unwrap();
		assert_eq!((hits, rows[0].offset, rows[0].text.as_ref()), (1, 0, "/etc/hosts"));
		assert_eq!(index.string_page("/etc/", 0, 1).unwrap().0, 0);
		let calls = index.graph_calls(3, 1, 5, 1, false).unwrap();
		let fopen = index.inspect(3, Target::Call(calls[0].node.id), 0).unwrap();
		assert_eq!(fopen.arguments[0].value.text, "\"/etc/hosts\"");
		assert_eq!(fopen.arguments[1].value.text, "\"rb\"");
	};

	let mut ktr = KtrFile::open(&ktr_path).unwrap();
	ktr.attach_main_so(&so_path).unwrap();
	let index = TraceIndex::new(ktr);
	verify(&index);

	let atr = dir.path().join("rodata.atr");
	index.save_atr(&atr).unwrap();
	let restored = TraceIndex::open_atr(&atr).unwrap();
	verify(&restored);
	let mut elf = minimal_elf_with_rodata(0x2000, ro_blob);
	elf[56..58].copy_from_slice(&2u16.to_le_bytes());
	let ph = 64 + 56;
	elf.copy_within(64..ph, ph);
	elf[ph + 4..ph + 8].copy_from_slice(&6u32.to_le_bytes());
	elf[ph + 8..ph + 16].copy_from_slice(&0x1800u64.to_le_bytes());
	elf[ph + 16..ph + 24].copy_from_slice(&0x3000u64.to_le_bytes());
	let data = "静态数据".as_bytes();
	elf[ph + 32..ph + 40].copy_from_slice(&(data.len() as u64).to_le_bytes());
	elf[0x1800..0x1800 + data.len()].copy_from_slice(data);
	std::fs::write(&so_path, elf).unwrap();

	let bare = TraceIndex::new(KtrFile::open(&ktr_path).unwrap());
	bare.build();
	assert!(bare.so_string_page("", 0, 0).unwrap().is_none());
	bare.attach_so_image(&so_path).unwrap();
	assert_eq!(restored.so_string_page("静态数据", 0, 0).unwrap().unwrap().0, 0);
	restored.attach_so_image(&so_path).unwrap();
	let verify_data = |idx: &TraceIndex| {
		let (hits, rows) = idx.so_string_page("静态数据", 0, 3).unwrap().unwrap();
		assert_eq!((hits, rows[0].offset), (1, 0x1000));
		assert!(idx.so_string_page("静态数据", 1, 2).unwrap().unwrap().1.is_empty());
		assert_eq!(idx.so_bytes(base + 0x1000, data.len()).unwrap(), data.iter().copied().map(Some).collect::<Vec<_>>());
		assert_eq!(idx.string_page("静态数据", 0, 3).unwrap().0, 0);
	};
	verify_data(&bare);
	verify_data(&restored);
	let with_data = dir.path().join("image.atr");
	restored.save_atr(&with_data).unwrap();
	let reopened = TraceIndex::open_atr(&with_data).unwrap();
	reopened.build();
	verify_data(&reopened);
	std::fs::remove_file(&ktr_path).unwrap();
	std::fs::remove_file(&so_path).unwrap();
	verify(&TraceIndex::open_atr(&atr).unwrap());
}

#[test]
fn orphan_snaps_are_ignored_and_split_excludes_snaps_from_steps() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("orphan_split.ktr");
	let base = 0x1000u64;
	let header = KtrHeader {
		magic: KTRACE_FILE_MAGIC,
		version: 2,
		target_pid: 11,
		module_base: base,
		entry_pc: base,
		module_name: "test.so".into(),
		ranges: vec![VaRange {
			start: base,
			end: base + 0x1000,
		}],
	};
	let mut writer = KtrWriter::create(&path, &header).unwrap();
	let regs = [0u64; KTRACE_REG_COUNT];
	let push_insn = |w: &mut KtrWriter, ts: u64, pc: u64, insn: u32, flags: u16, inv: u32| {
		w.write_record(&RawRecord {
			timestamp: ts,
			pc,
			reg_mask: (1 << KTRACE_REG_COUNT) - 1,
			tid: 11,
			insn,
			cpu: 0,
			flags: KTRACE_REC_FULL_REGS | flags,
			invocation_id: inv,
			reg_vals: regs,
			reg_count: KTRACE_REG_COUNT as u8,
		})
		.unwrap();
	};

	push_insn(&mut writer, 10, base, 0xd503_201f, 0, 1);
	writer
		.write_record(&snap_record(11, 11, 1, 0x20000, b"orphan_after_nop\0"))
		.unwrap();
	push_insn(&mut writer, 20, base + 4, 0xd63f_0120, 0, 1);
	writer
		.write_record(&snap_record(11, 21, 1, 0x20100, b"valid_call_arg\0"))
		.unwrap();
	writer
		.write_record(&snap_record(11, 22, 2, 0x20200, b"wrong_inv_snap\0"))
		.unwrap();
	push_insn(&mut writer, 30, base + 8, 0xd503_201f, KTRACE_REC_EXT_RETURN, 1);

	let written_steps = writer.finish_with_trailer(&KtrTrailer::default()).unwrap();
	assert_eq!(written_steps, 3);

	let ktr = KtrFile::open(&path).unwrap();
	let index = TraceIndex::new(ktr);
	index.build();
	let indexed = index.steps(11, 0).unwrap();
	assert_eq!(indexed.len(), 3);
	assert!(indexed[0].mem.is_empty());
	assert!(indexed[1].mem.iter().any(|m| m.addr == 0x20100));
	assert!(!indexed[1].mem.iter().any(|m| m.addr == 0x20200));

	let mut streamed = Vec::new();
	cortex_core::stream_decode(
		&KtrFile::open(&path).unwrap(),
		&cortex_core::DecodeOptions {
			tid: Some(11),
			..Default::default()
		},
		|s| {
			streamed.push(s);
			Ok(true)
		},
	)
	.unwrap();
	assert_eq!(streamed.len(), 3);
	assert!(streamed[0].mem.is_empty());
	assert!(streamed[1].mem.iter().any(|m| m.addr == 0x20100));
	assert!(!streamed[1].mem.iter().any(|m| m.addr == 0x20200));

	let split_dir = dir.path().join("split");
	let splits = cortex_core::split_invocations(&KtrFile::open(&path).unwrap(), &split_dir, Some(2))
		.unwrap();
	assert_eq!(splits.len(), 1);
	assert_eq!(splits[0].steps, 2);
	let split_ktr = KtrFile::open(&splits[0].path).unwrap();
	assert_eq!(split_ktr.trailer.meta.as_ref().unwrap().total_steps, 2);
}
