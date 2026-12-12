import type { TraceStep } from "../lib/types";

const conditions = ["EQ", "NE", "CS", "CC", "MI", "PL", "VS", "VC", "HI", "LS", "GE", "LT", "GT", "LE", "AL", "NV"];
const predicates = ["Z = 1", "Z = 0", "C = 1", "C = 0", "N = 1", "N = 0", "V = 1", "V = 0",
	"C = 1 and Z = 0", "C = 0 or Z = 1", "N = V", "N ≠ V", "Z = 0 and N = V", "Z = 1 or N ≠ V", "always", "always"];

export function branchDecision(row: TraceStep) {
	const word = row.insn >>> 0;
	let taken: boolean, test: string, width: number, source: number | null;
	if ((word >>> 24) === 0x54) {
		const condition = word & 15;
		const nzcv = Number((BigInt(row.regs[32]) >> 28n) & 15n);
		const n = !!(nzcv & 8), z = !!(nzcv & 4), c = !!(nzcv & 2), v = !!(nzcv & 1);
		taken = [z, !z, c, !c, n, !n, v, !v, c && !z, !c || z, n === v, n !== v, !z && n === v, z || n !== v, true, true][condition];
		test = conditions[condition] + " · " + predicates[condition];
		if (condition < 14) test += " · NZCV " + nzcv.toString(2).padStart(4, "0");
		width = 19;
		source = condition >= 14 ? null : 32;
	} else {
		const op = word & 0x7e000000;
		if (op !== 0x34000000 && op !== 0x36000000) return null;
		const wide = !!(word >>> 31), rt = word & 31, nonzero = !!(word & 0x1000000);
		const value = rt === 31 ? 0n : BigInt.asUintN(wide ? 64 : 32, BigInt(row.regs[rt]));
		const name = (wide ? "X" : "W") + (rt === 31 ? "ZR" : rt);
		const bit = ((word >>> 31) << 5) | ((word >>> 19) & 31), bitTest = op === 0x36000000;
		const tested = bitTest ? (value >> BigInt(bit)) & 1n : value;
		taken = nonzero ? tested !== 0n : tested === 0n;
		test = name + "=0x" + value.toString(16) + (bitTest ? " · bit " + bit + "=" + tested : "") + (nonzero ? " · test ≠ 0" : " · test = 0");
		width = bitTest ? 14 : 19;
		source = rt === 31 ? null : rt;
	}
	const displacement = ((word >>> 5) << (32 - width)) >> (32 - width);
	const pc = BigInt(row.pc);
	const address = (delta: number) => "0x" + BigInt.asUintN(64, pc + BigInt(delta)).toString(16);
	return { taken, test, source, target: address(4 * displacement), fall: address(4) };
}
