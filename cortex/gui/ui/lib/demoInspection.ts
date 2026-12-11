import { sampleMethods, sampleBase } from "./demo";
import { hexCompact } from "./format";
import type { CallNode, Inspection, SvcInfo } from "./types";

export function demoInspection(event: CallNode | SvcInfo): Inspection {
	const syscall = "number" in event;
	const names: Record<string, string[]> = {
		GetEnv: ["vm", "envOut", "version"], RegisterNatives: ["env", "class", "methods", "count"],
		mprotect: ["addr", "length", "prot"], memcpy: ["dest", "src", "size"],
		clock_gettime: ["clock", "timespec"], close: ["fd"], openat: ["dirfd", "path", "flags", "mode"],
	};
	const labels = names[event.name];
	const args = labels ? event.args.slice(0, labels.length) : event.args;
	const methods = !syscall && event.name === "RegisterNatives" ? sampleMethods.map((m, index) => ({
		index, name: { text: JSON.stringify(m.name), raw: null },
		signature: { text: JSON.stringify(m.signature), raw: null },
		function: { text: "libDexHelper.so+" + hexCompact(m.offset), raw: hexCompact(sampleBase + m.offset) },
	})) : [];
	const ret = syscall ? event.ret : event.ret_val;
	return { arguments: args.map((value, i) => ({ name: labels?.[i] ?? `x${i}`, value: { text: hexCompact(value), raw: null } })),
		result: { text: ret === null ? "Not recorded" : syscall ? BigInt(ret).toString() : hexCompact(ret), raw: null },
		typed: !!labels, variadic_registers: [], method_count: methods.length, methods };
}
