export type Access = "all" | "read" | "write" | "snapshot";
export type Query =
	| { type: "register"; register: number; step: number; source: boolean; after: boolean }
	| { type: "memory"; address: string; length: number; access: Access };

export type Origin =
	| { panel: "trace" | "registers"; tid: number; step: number; register: number; width?: number }
	| { panel: "memory" | "strings"; address: string; length: number };

export interface Hit {
	step: number;
	pc: string;
	function: string;
	instruction: string;
	kind: string;
	access: { address: string; size: number; value: string | null; confidence: import("../lib/types").Confidence } | null;
}

export interface Page {
	hits: Hit[];
	next: number | null;
	reason: string | null;
	stop: number | null;
}
