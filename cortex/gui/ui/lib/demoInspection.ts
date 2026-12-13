import { sampleMethods } from "./demo";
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
	const methods = !syscall && event.name === "RegisterNatives" ? sampleMethods : [];
	const ret = syscall ? event.ret : event.ret_val;
	return {
		arguments: args.map((value, i) => {
			const name = labels?.[i] ?? `x${i}`;
			const text = hexCompact(value);
			const address = BigInt(value) !== 0n && ["vm", "envOut", "env", "class", "methods", "addr", "dest", "src", "timespec", "path"].includes(name);
			return { name, value: { text, raw: address ? text : null, is_address: address } };
		}),
		result: { text: ret === null ? "Not recorded" : syscall ? BigInt(ret).toString() : hexCompact(ret), raw: null, is_address: false },
		typed: !!labels, variadic_registers: [], method_count: methods.length, methods,
	};
}
