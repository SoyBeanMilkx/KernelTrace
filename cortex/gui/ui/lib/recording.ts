import type { TraceSessionInfo } from "./types";

const STATUS = 1;
const SNAP_READ_ERROR = 1 << 5;
const NO_SNAP = 1 << 5;
const SNAP_RAW = 1 << 6;
const NO_LOSSLESS = 1 << 7;

export function recordingInfo({ meta, capture }: TraceSessionInfo) {
	const missingStatus = capture?.result_flags != null && !(capture.result_flags & STATUS);
	const flags = meta?.cfg_flags ?? capture?.subset?.cfg_flags;
	const disabled = flags != null && (flags & NO_SNAP) !== 0;
	const errors = capture?.snap_read_errors;
	const partial = ((capture?.result_flags ?? 0) & SNAP_READ_ERROR) !== 0 || (errors ?? 0) > 0 || (capture?.dropped_snap ?? 0) > 0;
	const counts = [
		errors != null && `Read errors ${errors.toLocaleString()}`,
		capture?.dropped_snap && `Dropped records ${capture.dropped_snap.toLocaleString()}`,
	].filter(Boolean).join(" · ");
	const raw = flags != null && (flags & SNAP_RAW) !== 0;
	const noPressure = flags != null && (flags & NO_LOSSLESS) !== 0;
	const coverage = disabled ? "NO_SNAP disables memory snapshots." :
		(raw ? "SNAP_RAW allows raw bytes when string detection fails. " : "") +
		"Capture rules and size limits can leave gaps even when no errors are reported.";
	const config = [
		["Config flags", flags == null ? "Unknown" : "0x" + flags.toString(16),
			flags == null ? "No configuration was recorded." : capture?.subset ? "Inherited from the source recording." : "Recorder configuration."],
		["Snapshots", partial ? "Partial" : disabled ? "Disabled" : raw ? "Raw fallback" : "Unknown coverage",
			partial ? counts || "One or more requested snapshots could not be fully read or written." :
				[counts, coverage].filter(Boolean).join(" · ")],
		["Backpressure", noPressure ? "Disabled" : "Unknown",
			noPressure ? "NO_LOSSLESS disables backpressure." : "Older recorders did not report this setting."],
	];
	const vectors = capture?.vector_coverage;
	if (vectors && (vectors !== "unknown" || capture.vec_missing != null)) {
		const labels = { partial: "Partial", disabled: "Disabled", no_reported_gaps: "No gaps reported", unknown: "Unknown coverage" };
		config.push(["Q/V registers", labels[vectors], vectors === "disabled" ? "Vector recording disabled." :
			capture.vec_missing == null ? "Missing count unavailable." : "Missing samples " + BigInt(capture.vec_missing).toLocaleString()]);
	}
	const dropped = meta?.dropped_records.toLocaleString() ?? "Unknown";
	return {
		config,
		status: missingStatus ? null : meta,
		dropped: missingStatus && meta ? "Observed " + dropped : dropped,
		dropDetail: missingStatus ? "Final status unavailable. The observed count is a lower bound." : "Totals cannot locate every missing instruction.",
	};
}
