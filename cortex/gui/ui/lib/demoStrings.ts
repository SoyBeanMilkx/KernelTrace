import { LoadedWorkspace, StringSource, TraceString } from "./types";

export function demoStrings(workspace: LoadedWorkspace, source: StringSource): TraceString[] {
	const found = new Map<string, TraceString>();
	const decoder = new TextDecoder();
	function scan(bytes: Map<bigint, number>, tid: number | null, step: number, at: bigint) {
		const printable = (addr: bigint) => {
			const b = bytes.get(addr) ?? 0;
			return b >= 32 && b !== 127 && b <= 244;
		};
		if (!printable(at)) return;
		let start = at;
		while (printable(start - 1n)) start--;
		const run: number[] = [];
		for (let a = start; printable(a); a++) run.push(bytes.get(a)!);
		// Recover offsets from the original bytes when an invalid UTF-8 sequence splits a run.
		let pos = 0;
		for (const match of decoder.decode(Uint8Array.from(run)).matchAll(/[^\p{Cc}\uFFFD]+/gu)) {
			const text = match[0];
			if ([...text].length < 4) continue;
			const encoded = new TextEncoder().encode(text);
			while (pos < run.length && !encoded.every((b, i) => run[pos + i] === b)) pos++;
			if (pos === run.length) break;
			const va = start + BigInt(pos);
			const address = "0x" + va.toString(16);
			const key = `${tid}/${address}/${text}`;
			if (!found.has(key)) found.set(key, tid === null
				? { tid, step: null, address, text, offset: "0x" + (va - BigInt(workspace.session.module_base)).toString(16) }
				: { tid, step, address, text, offset: null });
			pos += encoded.length;
		}
	}
	if (source === "so") {
		for (const seg of workspace.memorySegments.filter(s => s.soImage)) {
			const bytes = new Map(seg.bytes.map((b, i) => [seg.base + BigInt(i), b]));
			for (const a of bytes.keys()) {
				const b = bytes.get(a - 1n) ?? 0;
				if (b < 32 || b === 127 || b > 244) scan(bytes, null, 0, a);
			}
		}
	} else for (const steps of Object.values(workspace.stepsByTid)) {
		const bytes = new Map<bigint, number>();
		for (const row of steps) {
			for (const access of row.mem) {
				if (access.value === null) continue;
				let v = BigInt.asUintN(64, BigInt(access.value));
				for (let i = 0; i < access.size; i++) {
					bytes.set(BigInt(access.addr) + BigInt(i), Number(v & 255n));
					v >>= 8n;
				}
				for (let i = 0; i < access.size; i++) scan(bytes, row.tid, row.step, BigInt(access.addr) + BigInt(i));
			}
		}
	}
	return [...found.values()].sort((a, b) => (a.tid ?? 0) - (b.tid ?? 0) || Number(BigInt(a.address) - BigInt(b.address)) || (a.step ?? 0) - (b.step ?? 0));
}
