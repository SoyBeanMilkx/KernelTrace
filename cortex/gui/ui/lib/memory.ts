import {
	MemoryByte,
	MemorySearchHit,
	MemorySearchMode,
	MemorySegment,
	TraceStep,
} from "./types";

export const BYTES_PER_ROW = 16;
export const MAX_MEMORY_ROWS = 65536 / BYTES_PER_ROW;
export const ADDRESS_LIMIT = 1n << 64n;

export interface MemorySnapshot {
	bytes: Map<bigint, MemoryByte>;
	touchedAtStep: Set<bigint>;
	regionBases: bigint[];
	tags?: number[];
}

export function buildMemorySnapshot(
	segments: MemorySegment[],
	steps: TraceStep[],
	upToStep: number,
): MemorySnapshot {
	const bytes = new Map<bigint, MemoryByte>();
	const touchedAtStep = new Set<bigint>();

	for (const seg of segments) {
		for (let i = 0; i < seg.bytes.length; i++) {
			bytes.set(seg.base + BigInt(i), {
				value: seg.bytes[i] & 0xff,
				lastStep: null,
				kind: "static", confidence: "observed",
			});
		}
	}

	for (const row of steps) {
		if (row.step > upToStep) {
			break;
		}
		for (const m of row.mem) {
			let v = BigInt(m.value ?? 0);
			for (let b = 0; b < m.size; b++) {
				const addr = BigInt(m.addr) + BigInt(b);
				bytes.set(addr, {
					value: m.value === null ? null : Number(v & 0xffn),
					lastStep: row.step,
					kind: m.kind, confidence: m.value !== null && row.step < upToStep ? "inferred" : m.confidence,
				});
				if (row.step === upToStep) {
					touchedAtStep.add(addr);
				}
				v >>= 8n;
			}
		}
	}

	const sortedAddrs = [...bytes.keys()].sort((a, b) => a < b ? -1 : a > b ? 1 : 0);
	const regionBases: bigint[] = [];
	let prevEnd = -1n;
	for (const addr of sortedAddrs) {
		const aligned = alignRow(addr);
		if (regionBases.length === 0 || aligned > prevEnd + 64n) {
			regionBases.push(aligned);
		}
		prevEnd = aligned + 16n;
	}

	return { bytes, touchedAtStep, regionBases };
}

export function alignRow(address: bigint): bigint {
	return address - address % BigInt(BYTES_PER_ROW);
}

export function memoryPageRows(base: bigint, rows: number): number {
	const remaining = (ADDRESS_LIMIT - base) / BigInt(BYTES_PER_ROW);
	return remaining < BigInt(rows) ? Number(remaining) : rows;
}

export function parseAddress(input: string): bigint | null {
	const hex = input.trim().replace(/^0x/i, "");
	return /^[0-9a-f]{1,16}$/i.test(hex) ? BigInt("0x" + hex) : null;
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

function formatAsciiPreview(bytes: Map<bigint, MemoryByte>, addr: bigint, len: number): string {
	const total = Math.min(Math.max(len, 16), 48);
	let out = "";
	for (let i = 0; i < total; i++) {
		const cell = bytes.get(addr + BigInt(i));
		if (cell?.value == null || cell.staleSince != null) {
			out += ".";
		} else if (cell.value >= 0x20 && cell.value <= 0x7e) {
			out += String.fromCharCode(cell.value);
		} else {
			out += ".";
		}
	}
	return out;
}

export function memoryPattern(mode: MemorySearchMode, query: string) {
	return mode === "hex" ? parseHexPattern(query) : Array.from(new TextEncoder().encode(query));
}

export function searchMemory(
	snapshot: MemorySnapshot,
	mode: MemorySearchMode,
	query: string,
): MemorySearchHit[] {
	const trimmed = mode === "text" ? query : query.trim();
	if (!trimmed) {
		return [];
	}

	if (mode === "addr") {
		const addr = parseAddress(trimmed);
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

	const pattern = memoryPattern(mode, trimmed);
	if (!pattern || pattern.length === 0) {
		return [];
	}

	const sorted = [...snapshot.bytes.keys()].sort((a, b) => a < b ? -1 : a > b ? 1 : 0);
	const hits: MemorySearchHit[] = [];

	for (const startAddr of sorted) {
		let matched = true;
		let lastStep: number | null = null;
		for (let i = 0; i < pattern.length; i++) {
			const cell = snapshot.bytes.get(startAddr + BigInt(i));
			if (cell?.value == null || cell.staleSince != null) {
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
		}
	}

	return hits;
}
