import {
	REC_FLAG_ATOMIC_SKIP,
	REC_FLAG_CALL_RETURN,
	REC_FLAG_EXT_RETURN,
	REC_FLAG_FUNC_RETURN,
	REC_FLAG_LOOP_BREAK,
} from "./types";

export interface EventBadge {
	label: string;
	cls: string;
}

export function hex64(value: number): string {
	const v = BigInt.asUintN(64, BigInt(Math.trunc(value)));
	return "0x" + v.toString(16).padStart(12, "0");
}

export function rawHex12(value: number): string {
	const v = BigInt.asUintN(64, BigInt(Math.trunc(value)));
	return v.toString(16).padStart(12, "0");
}

export function hexCompact(value: number): string {
	const v = BigInt.asUintN(64, BigInt(Math.trunc(value)));
	return "0x" + v.toString(16);
}

export function hex32(value: number): string {
	return (value >>> 0).toString(16).padStart(8, "0");
}

export function byteHex(value: number): string {
	return (value & 0xff).toString(16).padStart(2, "0");
}

export function byteAscii(value: number): string {
	return value >= 0x20 && value <= 0x7e ? String.fromCharCode(value) : ".";
}

export function formatBytes(bytes: number): string {
	if (bytes < 1024) {
		return `${bytes} B`;
	} else if (bytes < 1024 * 1024) {
		return `${(bytes / 1024).toFixed(1)} KB`;
	} else if (bytes < 1024 * 1024 * 1024) {
		return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
	}
	return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function decodePstateFlags(pstate: number): string {
	const n = (pstate >>> 31) & 1 ? "N" : "-";
	const z = (pstate >>> 30) & 1 ? "Z" : "-";
	const c = (pstate >>> 29) & 1 ? "C" : "-";
	const v = (pstate >>> 28) & 1 ? "V" : "-";
	return `${n}${z}${c}${v}`;
}

export function mnemonicTone(mnem: string, isExternalCall: boolean): string {
	if (mnem === "svc" || mnem === "brk" || mnem === "hlt" || mnem === "hvc") {
		return "text-[#c2254c]";
	} else if (mnem === "bl" || mnem === "blr" || mnem.startsWith("blra")) {
		return isExternalCall ? "text-[#26604a]" : "text-[#1d4ed8]";
	} else if (
		mnem === "ret" ||
		mnem === "retaa" ||
		mnem === "retab" ||
		mnem === "b" ||
		mnem === "br" ||
		mnem.startsWith("b.") ||
		mnem.startsWith("bra") ||
		mnem === "cbz" ||
		mnem === "cbnz" ||
		mnem === "tbz" ||
		mnem === "tbnz"
	) {
		return "text-[#6d28d9]";
	} else if (
		mnem.startsWith("ldxr") ||
		mnem.startsWith("stxr") ||
		mnem.startsWith("ldaxr") ||
		mnem.startsWith("stlxr") ||
		mnem.startsWith("crc32") ||
		mnem.startsWith("aes") ||
		mnem.startsWith("sha")
	) {
		return "text-[#111214]";
	}
	return "text-[#2c3038]";
}

export function eventBadges(flags: number): EventBadge[] {
	const out: EventBadge[] = [];
	if (flags & REC_FLAG_FUNC_RETURN) {
		out.push({ label: "FUNC_RET", cls: "bg-[#f3efff] text-[#6d28d9]" });
	}
	if (flags & REC_FLAG_EXT_RETURN) {
		out.push({ label: "EXT_RET", cls: "bg-[#edf7f2] text-[#26604a]" });
	}
	if (flags & REC_FLAG_LOOP_BREAK) {
		out.push({ label: "LOOP_BRK", cls: "bg-[#fdf0f3] text-[#c2254c]" });
	}
	if (flags & REC_FLAG_CALL_RETURN) {
		out.push({ label: "CALL_RET", cls: "bg-[#eef0f3] text-[#525866]" });
	}
	if (flags & REC_FLAG_ATOMIC_SKIP) {
		out.push({ label: "ATOMIC", cls: "bg-[#eef0f3] text-[#525866]" });
	}
	return out;
}
