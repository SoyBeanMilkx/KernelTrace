import type { TraceSessionInfo } from "./types";

const STATUS = 1;
const NO_SNAP = 1 << 5;
const SNAP_RAW = 1 << 6;
const NO_LOSSLESS = 1 << 7;

export function recordingInfo({ meta, capture }: TraceSessionInfo) {
	const missingStatus = capture?.result_flags != null && !(capture.result_flags & STATUS);
	const flags = meta?.cfg_flags ?? capture?.subset?.cfg_flags;
	const disabled = flags != null && (flags & NO_SNAP) !== 0;
	const raw = flags != null && (flags & SNAP_RAW) !== 0;
	const noPressure = flags != null && (flags & NO_LOSSLESS) !== 0;
	const config = [
		["Config flags", flags == null ? "Unknown" : "0x" + flags.toString(16),
			flags == null ? "No configuration was recorded." : capture?.subset ? "Inherited from the source recording." : "Recorder configuration."],
		["Snapshots", disabled ? "Disabled" : raw ? "Raw fallback" : "Unknown coverage",
			disabled ? "NO_SNAP disables memory snapshots." : (raw ? "SNAP_RAW allows raw bytes when string detection fails. " : "") +
				"A complete trace can still have gaps in snapshot coverage. Capture rules and size limits are unavailable."],
		["Backpressure", noPressure ? "Disabled" : "Unknown",
			noPressure ? "NO_LOSSLESS disables backpressure." : "Older recorders did not report this setting."],
	];
	const dropped = meta?.dropped_records.toLocaleString() ?? "Unknown";
	return {
		config,
		status: missingStatus ? null : meta,
		dropped: missingStatus && meta ? "Observed " + dropped : dropped,
		dropDetail: missingStatus ? "Final status unavailable. The observed count is a lower bound." : "Totals cannot locate every missing instruction.",
	};
}
