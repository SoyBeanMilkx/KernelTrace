import {
	MemoryByte,
	MemorySearchHit,
	MemorySearchMode,
	MemorySegment,
	TraceStep,
} from "./types";

export interface MemorySnapshot {
	bytes: Map<number, MemoryByte>;
	touchedAtStep: Set<number>;
	regionBases: number[];
}

export function buildMemorySnapshot(
	segments: MemorySegment[],
	steps: TraceStep[],
	upToStep: number,
): MemorySnapshot {
	const bytes = new Map<number, MemoryByte>();
	const touchedAtStep = new Set<number>();

	for (const seg of segments) {
		for (let i = 0; i < seg.bytes.length; i++) {
			bytes.set(seg.base + i, {
				value: seg.bytes[i] & 0xff,
				lastStep: null,
				isWrite: false,
			});
		}
	}

	for (const row of steps) {
		if (row.step > upToStep) {
			break;
		}
		for (const m of row.mem) {
			let v = BigInt.asUintN(64, BigInt(Math.trunc(m.value)));
			for (let b = 0; b < m.size; b++) {
				const addr = m.addr + b;
				bytes.set(addr, {
					value: Number(v & 0xffn),
					lastStep: row.step,
					isWrite: m.is_write,
				});
				if (row.step === upToStep) {
					touchedAtStep.add(addr);
				}
				v >>= 8n;
			}
		}
	}

	const sortedAddrs = [...bytes.keys()].sort((a, b) => a - b);
	const regionBases: number[] = [];
	let prevEnd = -1;
	for (const addr of sortedAddrs) {
		const aligned = Math.floor(addr / 16) * 16;
		if (regionBases.length === 0 || aligned > prevEnd + 64) {
			regionBases.push(aligned);
		}
		prevEnd = aligned + 16;
	}

	return { bytes, touchedAtStep, regionBases };
}

export function parseHexAddress(input: string): number | null {
	const clean = input.trim().replace(/^0x/i, "");
	if (!clean || !/^[0-9a-fA-F]+$/.test(clean)) {
		return null;
	}
	const val = Number.parseInt(clean, 16);
	return Number.isSafeInteger(val) && val >= 0 ? val : null;
}

function parseHexPattern(input: string): (number | null)[] | null {
	const compact = input.trim().replace(/0x/gi, "");
	if (!compact) {
		return null;
	}
	const tokens = compact.includes(" ")
		? compact.split(/\s+/).filter(Boolean)
		: compact.match(/.{1,2}/g) ?? [];
	if (tokens.length === 0) {
		return null;
	}
	const out: (number | null)[] = [];
	for (const tok of tokens) {
		if (tok === "??" || tok === "?") {
			out.push(null);
		} else if (/^[0-9a-fA-F]{1,2}$/.test(tok)) {
			out.push(Number.parseInt(tok, 16));
		} else {
			return null;
		}
	}
	return out;
}

function formatAsciiPreview(bytes: Map<number, MemoryByte>, addr: number, len: number): string {
	const total = Math.max(len, 16);
	let out = "";
	for (let i = 0; i < total; i++) {
		const cell = bytes.get(addr + i);
		if (!cell) {
			out += ".";
		} else if (cell.value >= 0x20 && cell.value <= 0x7e) {
			out += String.fromCharCode(cell.value);
		} else {
			out += ".";
		}
	}
	return out;
}

export function searchMemory(
	snapshot: MemorySnapshot,
	mode: MemorySearchMode,
	query: string,
): MemorySearchHit[] {
	const trimmed = query.trim();
	if (!trimmed) {
		return [];
	}

	if (mode === "addr") {
		const addr = parseHexAddress(trimmed);
		if (addr === null) {
			return [];
		}
		const cell = snapshot.bytes.get(addr);
		return [
			{
				addr,
				length: 1,
				preview: formatAsciiPreview(snapshot.bytes, addr, 16),
				lastStep: cell?.lastStep ?? null,
			},
		];
	}

	let pattern: (number | null)[] | null = null;
	if (mode === "hex") {
		pattern = parseHexPattern(trimmed);
	} else {
		pattern = [];
		for (let i = 0; i < trimmed.length; i++) {
			pattern.push(trimmed.charCodeAt(i) & 0xff);
		}
	}
	if (!pattern || pattern.length === 0) {
		return [];
	}

	const sorted = [...snapshot.bytes.keys()].sort((a, b) => a - b);
	const hits: MemorySearchHit[] = [];

	for (const startAddr of sorted) {
		let matched = true;
		let lastStep: number | null = null;
		for (let i = 0; i < pattern.length; i++) {
			const cell = snapshot.bytes.get(startAddr + i);
			if (!cell) {
				matched = false;
				break;
			}
			const want = pattern[i];
			if (want !== null && cell.value !== want) {
				matched = false;
				break;
			}
			if (cell.lastStep !== null && (lastStep === null || cell.lastStep > lastStep)) {
				lastStep = cell.lastStep;
			}
		}
		if (matched) {
			hits.push({
				addr: startAddr,
				length: pattern.length,
				preview: formatAsciiPreview(snapshot.bytes, startAddr, pattern.length),
				lastStep,
			});
			if (hits.length >= 64) {
				break;
			}
		}
	}

	return hits;
}
