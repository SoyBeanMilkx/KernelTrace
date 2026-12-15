import type { Confidence as Level } from "../lib/types";

const meanings = {
	observed: "Read directly from the recording or image",
	derived: "Calculated from recorded state",
	inferred: "Reconstructed from history or incomplete evidence",
	unknown: "Insufficient recorded evidence",
};

export function Confidence({ level }: { level: Level }) {
	return <span className={"text-caption capitalize " + (level === "unknown" || level === "inferred" ? "text-event" : "text-muted")}
		title={meanings[level]}>{level}</span>;
}
