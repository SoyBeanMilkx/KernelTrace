import { hexCompact } from "./format";
import {
	CallEdge,
	CallGraph,
	CallNode,
	LoadedWorkspace,
	MemAccess,
	MemorySegment,
	REC_FLAG_ATOMIC_SKIP,
	REC_FLAG_CALL_RETURN,
	REC_FLAG_EXT_RETURN,
	REC_FLAG_FULL_REGS,
	REC_FLAG_FUNC_RETURN,
	REG_NAMES,
	RegDelta,
	SvcInfo,
	TraceStep,
} from "./types";

const BASE = 0x77e245f000;
const LIBC = 0x7a41800000;
const ART = 0x79b0200000;
const STK = 0x7fd8c01800;

// The built-in sample uses the same records for the Memory and Functions panels.
const METHOD_TABLE = BASE + 0x40200;
export const sampleMethods = [
	{ name: "nativeDecrypt", signature: "([B)[B", offset: 0x33420 },
	{ name: "verifySig", signature: "([B)Z", offset: 0x33b10 },
];
export const sampleBase = BASE;
interface StepOpt {
	flags?: number;
	regs?: Record<number, number | bigint>;
	mem?: MemAccess[];
	svc?: SvcInfo;
	call?: string;
	cpu?: number;
}

interface StepSpec extends StepOpt {
	offset: number;
	insn: number;
	mnemonic: string;
	operands: string;
	depth: number;
	call_id: number;
}

const memR = (addr: number, value: number | bigint, size = 8): MemAccess => ({
	is_write: false,
	addr: hexCompact(addr),
	size,
	value: hexCompact(value),
});

const memW = (addr: number, value: number | bigint, size = 8): MemAccess => ({
	is_write: true,
	addr: hexCompact(addr),
	size,
	value: hexCompact(value),
});

function op(
	offset: number,
	insn: number,
	mnemonic: string,
	operands: string,
	depth: number,
	call_id: number,
	opt: StepOpt = {},
): StepSpec {
	return { offset, insn, mnemonic, operands, depth, call_id, ...opt };
}

function buildSteps(
	tid: number,
	baseTs: number,
	initRegs: number[],
	specs: StepSpec[],
): TraceStep[] {
	const regs = initRegs.map(hexCompact);
	return specs.map((sp, i) => {
		const deltas: RegDelta[] = [];
		if (sp.regs) {
			for (const [k, val] of Object.entries(sp.regs)) {
				const idx = Number(k);
				const after = hexCompact(val);
				if (regs[idx] !== after) {
					deltas.push({ index: idx, name: REG_NAMES[idx], before: regs[idx], after });
					regs[idx] = after;
				}
			}
		}
		const isRet = Boolean(sp.flags && (sp.flags & REC_FLAG_FUNC_RETURN));
		return {
			step: i,
			timestamp: String(baseTs + i * 38),
			tid,
			cpu: sp.cpu ?? (i > 120 ? 5 : 4),
			pc: hexCompact(isRet ? ART + 0x41a28c : BASE + sp.offset),
			offset: hexCompact(isRet ? 0 : sp.offset),
			insn: sp.insn,
			mnemonic: sp.mnemonic,
			operands: sp.operands,
			flags: (i === 0 ? REC_FLAG_FULL_REGS : 0) | (sp.flags ?? 0),
			depth: sp.depth,
			call_id: sp.call_id,
			regs: [...regs],
			deltas,
			mem: sp.mem ?? [],
			svc: sp.svc ?? null,
			call_target: sp.call ?? null,
			call_is_external: Boolean(sp.call && sp.call.includes("!")),
		};
	});
}

function pushXorLoop(
	specs: StepSpec[],
	callId: number,
	baseOff: number,
	rounds: number,
	seed: bigint,
	key: number,
	mutateKey: boolean,
): number {
	let acc = key;
	for (let r = 0; r < rounds; r++) {
		const addr = BASE + baseOff + r * 8;
		const loaded = (seed + BigInt(r * (mutateKey ? 0x1031 : 0x409))) & 0xffffffffffffn;
		if (mutateKey) {
			acc = ((acc ^ Number(loaded & 0xffffffffn)) + 0x9e3779b9) >>> 0;
		}
		const stored = (Number(loaded) ^ acc) >>> 0;
		specs.push(
			op(0x33890, 0xf8636809, "ldr", "x9, [x0, x3]", 2, callId, {
				regs: { 3: r * 8, 9: loaded },
				mem: [memR(addr, loaded)],
			}),
			op(0x33894, 0xca020129, "eor", "x9, x9, x2", 2, callId, {
				regs: { 9: stored, 32: r === rounds - 1 ? 0x40000000 : 0x20000000 },
			}),
			op(0x33898, 0xf8236809, "str", "x9, [x0, x3]", 2, callId, {
				mem: [memW(addr, stored)],
			}),
			op(0x3389c, 0x91002063, "add", "x3, x3, #0x8", 2, callId, {
				regs: mutateKey ? { 3: (r + 1) * 8, 2: acc } : { 3: (r + 1) * 8 },
			}),
			op(0x338a0, 0xeb01007f, "cmp", "x3, x1", 2, callId, {
				regs: { 32: r === rounds - 1 ? 0x60000000 : 0x80000000 },
			}),
			op(0x338a4, 0x54ffff63, "b.lo", "#0x33890", 2, callId),
		);
	}
	specs.push(op(0x338a8, 0xd65f03c0, "ret", "", 2, callId, { regs: { 0: mutateKey ? acc : 1 } }));
	return acc;
}

function makeMainThread(): { steps: TraceStep[]; graph: CallGraph } {
	const init = new Array<number>(33).fill(0);
	init[0] = 0x78c4102000;
	init[2] = BASE;
	init[29] = STK + 0x90;
	init[30] = ART + 0x41a28c;
	init[31] = STK;
	init[32] = 0x60000000;

	const s: StepSpec[] = [
		op(0x33018, 0xa9ba7bfd, "stp", "x29, x30, [sp, #-0x60]!", 0, 1, {
			flags: REC_FLAG_FULL_REGS,
			regs: { 31: STK - 0x60 },
			mem: [memW(STK - 0x60, STK + 0x90), memW(STK - 0x58, ART + 0x41a28c)],
		}),
		op(0x3301c, 0xa9014ff4, "stp", "x20, x19, [sp, #0x10]", 0, 1, {
			mem: [memW(STK - 0x50, 0), memW(STK - 0x48, 0)],
		}),
		op(0x33020, 0x910003fd, "mov", "x29, sp", 0, 1, { regs: { 29: STK - 0x60 } }),
		op(0x33024, 0xaa0003f3, "mov", "x19, x0", 0, 1, { regs: { 19: 0x78c4102000 } }),
		op(0x33028, 0xf9400008, "ldr", "x8, [x0]", 0, 1, {
			regs: { 8: ART + 0x628000 },
			mem: [memR(0x78c4102000, ART + 0x628000)],
		}),
		op(0x3302c, 0xf9401908, "ldr", "x8, [x8, #0x30]", 0, 1, {
			regs: { 8: ART + 0x2c4810 },
			mem: [memR(ART + 0x628030, ART + 0x2c4810)],
		}),
		op(0x33030, 0x9100e3e1, "add", "x1, sp, #0x38", 0, 1, { regs: { 1: STK - 0x28 } }),
		op(0x33034, 0x528000c2, "mov", "w2, #0x10006", 0, 1, { regs: { 2: 0x10006 } }),
		op(0x33038, 0xd63f0100, "blr", "x8", 0, 1, {
			call: "libart.so!GetEnv",
			regs: { 30: BASE + 0x3303c },
		}),
		op(0x3303c, 0x35000440, "cbnz", "w0, #0x330c4", 0, 1, {
			flags: REC_FLAG_EXT_RETURN | REC_FLAG_FULL_REGS,
			regs: { 0: 0, 20: 0x78c4180400 },
		}),
		op(0x33040, 0xf9401fe0, "ldr", "x0, [sp, #0x38]", 0, 1, {
			regs: { 0: 0x78c4180400 },
			mem: [memR(STK - 0x28, 0x78c4180400)],
		}),
		op(0x33044, 0x900001e1, "adrp", "x1, #0x77e249b000", 0, 1, { regs: { 1: BASE + 0x3c000 } }),
		op(0x33048, 0x91120021, "add", "x1, x1, #0x480", 0, 1, { regs: { 1: BASE + 0x3c480 } }),
		op(0x3304c, 0x52802002, "mov", "w2, #0x100", 0, 1, { regs: { 2: 0x100 } }),
		op(0x33050, 0x940000f4, "bl", "#0x33420", 0, 1, {
			call: "sub_33420_decrypt_table",
			regs: { 30: BASE + 0x33054 },
		}),
	];

	const decStart = s.length;
	s.push(
		op(0x33420, 0xa9bd7bfd, "stp", "x29, x30, [sp, #-0x30]!", 1, 3, {
			regs: { 31: STK - 0x90 },
			mem: [memW(STK - 0x90, STK - 0x60), memW(STK - 0x88, BASE + 0x33054)],
		}),
		op(0x33424, 0x910003fd, "mov", "x29, sp", 1, 3, { regs: { 29: STK - 0x90 } }),
		op(0x33428, 0xd2800708, "mov", "x8, #0x38", 1, 3, {
			regs: { 8: 56, 0: 0xffffff9c, 1: BASE + 0x41010, 2: 0 },
		}),
		op(0x3342c, 0xd4000001, "svc", "#0", 1, 3, {
			svc: { number: 56, name: "openat", args: [0xffffff9c, BASE + 0x41010, 0, 0, 0, 0].map(hexCompact), ret: hexCompact(47) },
		}),
		op(0x33430, 0x37f801c0, "tbnz", "w0, #0x1f, #0x33468", 1, 3, {
			flags: REC_FLAG_FULL_REGS,
			regs: { 0: 47, 21: 47 },
		}),
		op(0x33434, 0x900001c0, "adrp", "x0, #0x77e2499000", 1, 3, { regs: { 0: BASE + 0x3a000 } }),
		op(0x33438, 0x52820001, "mov", "w1, #0x1000", 1, 3, { regs: { 1: 0x1000 } }),
		op(0x3343c, 0x528000e2, "mov", "w2, #0x7", 1, 3, { regs: { 2: 0x7 } }),
		op(0x33440, 0x97fffc10, "bl", "mprotect@plt", 1, 3, {
			call: "libc.so!mprotect",
			regs: { 30: BASE + 0x33444 },
		}),
		op(0x33444, 0x35000120, "cbnz", "w0, #0x33468", 1, 3, {
			flags: REC_FLAG_EXT_RETURN | REC_FLAG_FULL_REGS,
			regs: { 0: 0 },
		}),
		op(0x33448, 0x94000112, "bl", "#0x33890", 1, 3, {
			call: "sub_33890_xor_block",
			regs: { 0: BASE + 0x3c480, 1: 0x80, 2: 0x5a3c9e17, 30: BASE + 0x3344c },
		}),
	);

	const xor1Start = s.length;
	const acc = pushXorLoop(s, 5, 0x3c480, 16, 0x1122334455660000n, 0x5a3c9e17, true);
	const xor1End = s.length - 1;

	s.push(
		op(0x3344c, 0x91020000, "add", "x0, x0, #0x80", 1, 3, {
			regs: { 0: BASE + 0x3c500, 1: 0x80, 2: acc },
		}),
		op(0x33450, 0x97fffc20, "bl", "memcpy@plt", 1, 3, {
			call: "libc.so!memcpy",
			regs: { 0: STK - 0x40, 1: BASE + 0x3c480, 2: 0x80, 30: BASE + 0x33454 },
		}),
		op(0x33454, 0x9400010f, "bl", "#0x33890", 1, 3, {
			flags: REC_FLAG_EXT_RETURN | REC_FLAG_FULL_REGS,
			call: "sub_33890_xor_block",
			regs: { 0: BASE + 0x3c500, 1: 0x40, 2: 0xa7b319c1, 30: BASE + 0x33458 },
		}),
	);

	const xor2Start = s.length;
	pushXorLoop(s, 7, 0x3c500, 8, 0x8877665544330000n, 0xa7b319c1, false);
	const xor2End = s.length - 1;

	s.push(
		op(0x33458, 0x940001ae, "bl", "#0x33b10", 1, 3, {
			call: "sub_33b10_verify_crc",
			regs: { 0: BASE + 0x3c480, 1: 0x100, 30: BASE + 0x3345c },
		}),
	);

	const crcStart = s.length;
	s.push(
		op(0x33b10, 0x12800008, "mov", "w8, #-0x1", 2, 8, { regs: { 8: 0xffffffff } }),
		op(0x33b14, 0xc85f7c09, "ldxr", "x9, [x0]", 2, 8, { regs: { 9: 0x4b545243 } }),
		op(0x33b24, 0x1ac94508, "crc32cb", "w8, w8, w9", 2, 8, {
			flags: REC_FLAG_ATOMIC_SKIP | REC_FLAG_FULL_REGS,
			regs: { 8: 0x8f21c409 },
		}),
		op(0x33b28, 0x52800020, "mov", "w0, #0x1", 2, 8, { regs: { 0: 1 } }),
		op(0x33b2c, 0xd65f03c0, "ret", "", 2, 8),
	);
	const crcEnd = s.length - 1;

	s.push(
		op(0x3345c, 0xd2800728, "mov", "x8, #0x39", 1, 3, { regs: { 8: 57, 0: 47 } }),
		op(0x33460, 0xd4000001, "svc", "#0", 1, 3, {
			svc: { number: 57, name: "close", args: [47, 0, 0, 0, 0, 0].map(hexCompact), ret: hexCompact(0) },
		}),
		op(0x33464, 0xa8c37bfd, "ldp", "x29, x30, [sp], #0x30", 1, 3, {
			flags: REC_FLAG_FULL_REGS,
			regs: { 0: 0, 29: STK - 0x60, 30: BASE + 0x33054, 31: STK - 0x60 },
			mem: [memR(STK - 0x90, STK - 0x60), memR(STK - 0x88, BASE + 0x33054)],
		}),
		op(0x33468, 0xd65f03c0, "ret", "", 1, 3),
	);
	const decEnd = s.length - 1;

	const regStep = s.length;
	s.push(
		op(0x33054, 0xaa1403e0, "mov", "x0, x20", 0, 1, { regs: { 0: 0x78c4180400 } }),
		op(0x33058, 0x90000201, "adrp", "x1, #0x77e249f000", 0, 1, {
			regs: { 1: BASE + 0x40000, 2: METHOD_TABLE, 3: sampleMethods.length },
		}),
		op(0x3305c, 0xf9400288, "ldr", "x8, [x20]", 0, 1, {
			regs: { 8: ART + 0x640100 },
			mem: [memR(0x78c4180400, ART + 0x640100)],
		}),
		op(0x33060, 0xf9435d08, "ldr", "x8, [x8, #0x6b8]", 0, 1, {
			regs: { 8: ART + 0x319a40 },
			mem: [memR(ART + 0x6407b8, ART + 0x319a40)],
		}),
		op(0x33064, 0xd63f0100, "blr", "x8", 0, 1, {
			call: "libart.so!RegisterNatives",
			regs: { 30: BASE + 0x33068 },
		}),
		op(0x33068, 0x528000c0, "mov", "w0, #0x10006", 0, 1, {
			flags: REC_FLAG_CALL_RETURN | REC_FLAG_FULL_REGS,
			regs: { 0: 0x10006 },
		}),
		op(0x3306c, 0xa9414ff4, "ldp", "x20, x19, [sp, #0x10]", 0, 1, {
			regs: { 19: 0, 20: 0 },
			mem: [memR(STK - 0x50, 0), memR(STK - 0x48, 0)],
		}),
		op(0x33070, 0xa8c67bfd, "ldp", "x29, x30, [sp], #0x60", 0, 1, {
			regs: { 29: STK + 0x90, 30: ART + 0x41a28c, 31: STK },
			mem: [memR(STK - 0x60, STK + 0x90), memR(STK - 0x58, ART + 0x41a28c)],
		}),
		op(0x33074, 0xd65f03c0, "ret", "", 0, 1),
		op(0x0, 0x7100001f, "cmp", "w0, #0x0", 0, 1, {
			flags: REC_FLAG_FUNC_RETURN | REC_FLAG_FULL_REGS,
		}),
	);

	const steps = buildSteps(18422, 9_842_110_400, init, s);
	const nodes: CallNode[] = [
		{ id: 1, parent_id: null, tid: 18422, name: "JNI_OnLoad", module: "libDexHelper.so", target_va: hexCompact(BASE + 0x33018), target_offset: hexCompact(0x33018), is_external: false, depth: 0, start_step: 0, end_step: steps.length - 1, self_steps: 24, total_steps: steps.length, args: [0x78c4102000, 0, BASE, 0].map(hexCompact), ret_val: hexCompact(0x10006) },
		{ id: 2, parent_id: 1, tid: 18422, name: "GetEnv", module: "libart.so", target_va: hexCompact(ART + 0x2c4810), target_offset: hexCompact(0x2c4810), is_external: true, depth: 1, start_step: 8, end_step: 9, self_steps: 1, total_steps: 1, args: [0x78c4102000, STK - 0x28, 0x10006, 0].map(hexCompact), ret_val: hexCompact(0) },
		{ id: 3, parent_id: 1, tid: 18422, name: "sub_33420_decrypt_table", module: "libDexHelper.so", target_va: hexCompact(BASE + 0x33420), target_offset: hexCompact(0x33420), is_external: false, depth: 1, start_step: decStart, end_step: decEnd, self_steps: 18, total_steps: decEnd - decStart + 1, args: [0x78c4180400, BASE + 0x3c480, 0x100, 0].map(hexCompact), ret_val: hexCompact(0) },
		{ id: 4, parent_id: 3, tid: 18422, name: "mprotect", module: "libc.so", target_va: hexCompact(LIBC + 0x9b420), target_offset: hexCompact(0x9b420), is_external: true, depth: 2, start_step: decStart + 8, end_step: decStart + 9, self_steps: 1, total_steps: 1, args: [BASE + 0x3a000, 0x1000, 7, 0].map(hexCompact), ret_val: hexCompact(0) },
		{ id: 5, parent_id: 3, tid: 18422, name: "sub_33890_xor_block", module: "libDexHelper.so", target_va: hexCompact(BASE + 0x33890), target_offset: hexCompact(0x33890), is_external: false, depth: 2, start_step: xor1Start, end_step: xor1End, self_steps: xor1End - xor1Start + 1, total_steps: xor1End - xor1Start + 1, args: [BASE + 0x3c480, 0x80, 0x5a3c9e17, 0].map(hexCompact), ret_val: hexCompact(acc) },
		{ id: 6, parent_id: 3, tid: 18422, name: "memcpy", module: "libc.so", target_va: hexCompact(LIBC + 0x48200), target_offset: hexCompact(0x48200), is_external: true, depth: 2, start_step: xor1End + 2, end_step: xor1End + 3, self_steps: 1, total_steps: 1, args: [STK - 0x40, BASE + 0x3c480, 0x80, 0].map(hexCompact), ret_val: hexCompact(STK - 0x40) },
		{ id: 7, parent_id: 3, tid: 18422, name: "sub_33890_xor_block", module: "libDexHelper.so", target_va: hexCompact(BASE + 0x33890), target_offset: hexCompact(0x33890), is_external: false, depth: 2, start_step: xor2Start, end_step: xor2End, self_steps: xor2End - xor2Start + 1, total_steps: xor2End - xor2Start + 1, args: [BASE + 0x3c500, 0x40, 0xa7b319c1, 0].map(hexCompact), ret_val: hexCompact(1) },
		{ id: 8, parent_id: 3, tid: 18422, name: "sub_33b10_verify_crc", module: "libDexHelper.so", target_va: hexCompact(BASE + 0x33b10), target_offset: hexCompact(0x33b10), is_external: false, depth: 2, start_step: crcStart, end_step: crcEnd, self_steps: crcEnd - crcStart + 1, total_steps: crcEnd - crcStart + 1, args: [BASE + 0x3c480, 0x100, 0, 0].map(hexCompact), ret_val: hexCompact(1) },
		{ id: 9, parent_id: 1, tid: 18422, name: "RegisterNatives", module: "libart.so", target_va: hexCompact(ART + 0x319a40), target_offset: hexCompact(0x319a40), is_external: true, depth: 1, start_step: regStep + 4, end_step: regStep + 5, self_steps: 1, total_steps: 1, args: [0x78c4180400, BASE + 0x40000, METHOD_TABLE, sampleMethods.length].map(hexCompact), ret_val: hexCompact(0) },
	];
	const edges: CallEdge[] = [
		{ from_id: 1, to_id: 2, count: 1, is_external: true },
		{ from_id: 1, to_id: 3, count: 1, is_external: false },
		{ from_id: 3, to_id: 4, count: 1, is_external: true },
		{ from_id: 3, to_id: 5, count: 1, is_external: false },
		{ from_id: 3, to_id: 6, count: 1, is_external: true },
		{ from_id: 3, to_id: 7, count: 1, is_external: false },
		{ from_id: 3, to_id: 8, count: 1, is_external: false },
		{ from_id: 1, to_id: 9, count: 1, is_external: true },
	];
	return { steps, graph: { nodes, edges } };
}

function makeWorkerThread(): { steps: TraceStep[]; graph: CallGraph } {
	const init = new Array<number>(33).fill(0);
	init[0] = BASE + 0x3c500;
	init[1] = 0x20;
	init[29] = STK - 0x4000;
	init[30] = LIBC + 0x71024;
	init[31] = STK - 0x4040;
	init[32] = 0x60000000;

	const s: StepSpec[] = [
		op(0x35100, 0xa9be7bfd, "stp", "x29, x30, [sp, #-0x20]!", 0, 10, {
			flags: REC_FLAG_FULL_REGS,
			cpu: 2,
			regs: { 31: STK - 0x4060 },
			mem: [memW(STK - 0x4060, STK - 0x4000), memW(STK - 0x4058, LIBC + 0x71024)],
		}),
		op(0x35104, 0x97fff9c0, "bl", "clock_gettime@plt", 0, 10, {
			cpu: 2,
			call: "libc.so!clock_gettime",
			regs: { 0: 1, 1: STK - 0x4050, 30: BASE + 0x35108 },
		}),
		op(0x35108, 0xf94007e0, "ldr", "x0, [sp, #0x10]", 0, 10, {
			flags: REC_FLAG_EXT_RETURN | REC_FLAG_FULL_REGS,
			cpu: 2,
			regs: { 0: 0x674e2910 },
			mem: [memR(STK - 0x4050, 0x674e2910)],
		}),
		op(0x3510c, 0xa8c27bfd, "ldp", "x29, x30, [sp], #0x20", 0, 10, {
			cpu: 2,
			regs: { 29: STK - 0x4000, 30: LIBC + 0x71024, 31: STK - 0x4040 },
		}),
		op(0x35110, 0xd65f03c0, "ret", "", 0, 10, { cpu: 2 }),
		op(0x0, 0xaa0003f4, "mov", "x20, x0", 0, 10, {
			flags: REC_FLAG_FUNC_RETURN | REC_FLAG_FULL_REGS,
			cpu: 2,
		}),
	];

	const steps = buildSteps(18459, 9_842_119_200, init, s);
	return {
		steps,
		graph: {
			nodes: [
				{ id: 10, parent_id: null, tid: 18459, name: "sub_35100_watchdog_tick", module: "libDexHelper.so", target_va: hexCompact(BASE + 0x35100), target_offset: hexCompact(0x35100), is_external: false, depth: 0, start_step: 0, end_step: steps.length - 1, self_steps: steps.length - 1, total_steps: steps.length, args: [BASE + 0x3c500, 0x20, 0, 0].map(hexCompact), ret_val: hexCompact(0x674e2910) },
				{ id: 11, parent_id: 10, tid: 18459, name: "clock_gettime", module: "libc.so", target_va: hexCompact(LIBC + 0x62140), target_offset: hexCompact(0x62140), is_external: true, depth: 1, start_step: 1, end_step: 2, self_steps: 1, total_steps: 1, args: [1, STK - 0x4050, 0, 0].map(hexCompact), ret_val: hexCompact(0) },
			],
			edges: [{ from_id: 10, to_id: 11, count: 1, is_external: true }],
		},
	};
}

function asciiBytes(text: string): number[] {
	return Array.from(text, (ch) => ch.charCodeAt(0) & 0xff);
}

function makeMemorySegments(): MemorySegment[] {
	const strings: number[] = [];
	const table = new DataView(new ArrayBuffer(sampleMethods.length * 24));
	const stringBase = METHOD_TABLE + table.byteLength;
	function storeString(s: string) {
		const address = stringBase + strings.length;
		strings.push(...asciiBytes(s), 0);
		return BigInt(address);
	}
	sampleMethods.forEach((method, i) => {
		table.setBigUint64(i * 24, storeString(method.name), true);
		table.setBigUint64(i * 24 + 8, storeString(method.signature), true);
		table.setBigUint64(i * 24 + 16, BigInt(BASE + method.offset), true);
	});
	return [
		{ label: "JNINativeMethod[]", base: BigInt(METHOD_TABLE), bytes: [...new Uint8Array(table.buffer), ...strings] },
		{
			soImage: true,
			label: "libDexHelper.so .rodata",
			base: BigInt(BASE + 0x41010),
			bytes: asciiBytes(
				"/proc/self/maps\0com/chaoxing/mobile/DexHelper\0JNI_OnLoad\0nativeInit\0(Landroid/content/Context;)V\0",
			),
		},
		{
			soImage: true,
			label: "libDexHelper.so .data (JNI methods)",
			base: BigInt(BASE + 0x40000),
			bytes: asciiBytes(
				"com/chaoxing/mobile/DexHelper\0\0\0nativeDecrypt\0\0\0([B)[B\0\0verifySig\0\0\0\0\0\0\0",
			),
		},
		{
			soImage: true,
			label: "libDexHelper.so .data (decrypt_table)",
			base: BigInt(BASE + 0x3c480),
			bytes: Array.from({ length: 256 }, (_, i) => (0x4b + i * 19) & 0xff),
		},
	];
}

export function createDemoWorkspace(): LoadedWorkspace {
	const main = makeMainThread();
	const worker = makeWorkerThread();

	return {
		session: {
			path: "demo://libDexHelper_JNI_OnLoad.ktr",
			version: 1,
			target_pid: 18422,
			module_name: "libDexHelper.so",
			module_base: hexCompact(BASE),
			entry_pc: hexCompact(BASE + 0x33018),
			total_steps: main.steps.length + worker.steps.length,
			file_bytes: 1_842_912,
			ranges: [{ start: hexCompact(BASE + 0x24000), end: hexCompact(BASE + 0x89000) }],
			threads: [
				{
					tid: 18422,
					step_count: main.steps.length,
					call_count: main.graph.nodes.filter((n) => !n.is_external).length,
					ext_call_count: main.graph.nodes.filter((n) => n.is_external).length,
				},
				{
					tid: 18459,
					step_count: worker.steps.length,
					call_count: worker.graph.nodes.filter((n) => !n.is_external).length,
					ext_call_count: worker.graph.nodes.filter((n) => n.is_external).length,
				},
			],
			is_demo: true,
		},
		stepsByTid: { 18422: main.steps, 18459: worker.steps },
		callGraphsByTid: { 18422: main.graph, 18459: worker.graph },
		memorySegments: makeMemorySegments(),
	};
}
