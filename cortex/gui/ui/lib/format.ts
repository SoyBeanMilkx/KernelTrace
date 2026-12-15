import {
	type HexWord,
	REC_FLAG_ATOMIC_SKIP,
	REC_FLAG_GAP,
	REC_FLAG_CALL_RETURN,
	REC_FLAG_EXT_RETURN,
	REC_FLAG_FUNC_RETURN,
	REC_FLAG_LOOP_BREAK,
} from "./types";

export function compactFunctionName(name: string) {
	return name.replace(/^(?:libartd?\.so!)?(?:JNIEnv|JavaVM|art::(?:JNI<(?:true|false)>|JII|(?:\(anonymous namespace\)::)?CheckJ(?:NI|II)))::(\w+)$/, "$1");
}

export interface EventBadge {
	label: string;
	cls: string;
}

export function hexCompact(value: number | bigint | HexWord): HexWord {
	return typeof value === "string" ? value : `0x${BigInt.asUintN(64, BigInt(value)).toString(16)}`;
}

export function rawHex12(value: HexWord | bigint): string {
	return hexCompact(value).slice(2).padStart(12, "0");
}

export function hex64(value: HexWord | bigint): string {
	return "0x" + rawHex12(value);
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
		return "text-event";
	} else if (mnem === "bl" || mnem === "blr" || mnem.startsWith("blra")) {
		return isExternalCall ? "text-external" : "text-call";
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
		return "text-branch";
	} else if (
		mnem.startsWith("ldxr") ||
		mnem.startsWith("stxr") ||
		mnem.startsWith("ldaxr") ||
		mnem.startsWith("stlxr") ||
		mnem.startsWith("crc32") ||
		mnem.startsWith("aes") ||
		mnem.startsWith("sha")
	) {
		return "text-ink";
	}
	return "text-ink";
}

export function eventBadges(flags: number): EventBadge[] {
	const out: EventBadge[] = [];
	if (flags & REC_FLAG_GAP) out.push({ label: "GAP", cls: "bg-event-surface text-event" });
	if (flags & REC_FLAG_FUNC_RETURN) {
		out.push({ label: "FUNC_RET", cls: "bg-branch-surface text-branch" });
	}
	if (flags & REC_FLAG_EXT_RETURN) {
		out.push({ label: "EXT_RET", cls: "bg-external-surface text-external" });
	}
	if (flags & REC_FLAG_LOOP_BREAK) {
		out.push({ label: "LOOP_BRK", cls: "bg-event-surface text-event" });
	}
	if (flags & REC_FLAG_CALL_RETURN) {
		out.push({ label: "CALL_RET", cls: "bg-tone text-body" });
	}
	if (flags & REC_FLAG_ATOMIC_SKIP) {
		out.push({ label: "ATOMIC", cls: "bg-tone text-body" });
	}
	return out;
}
