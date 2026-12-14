import { FileBox } from "lucide-react";
import { DialogHeader, SurfaceDialog } from "./SurfaceDialog";
import { formatBytes, hex64 } from "../lib/format";
import { recordingInfo } from "../lib/recording";
import type { TraceSessionInfo } from "../lib/types";

export function MetaModal({ session, archiveVersion, onClose }: { session: TraceSessionInfo; archiveVersion?: number; onClose: () => void }) {
	const { capture } = session;
	const { status, config, dropped, dropDetail } = recordingInfo(session);
	const stats = capture?.accounting;
	const reason = ["Unknown", "Requested stop", "Return", "Step limit", "Loop limit", "Range exit", "Error"];
	const number = (v?: number | null) => v?.toLocaleString() ?? "Unknown";
	return <SurfaceDialog label="Trace metadata" className="metadata-dialog" onDismiss={onClose}>
		<DialogHeader title="Trace metadata" icon={<FileBox size={21} />} onClose={onClose} />
		<div className="metadata-body">
			<dl>
				<dt>Path</dt><dd>{session.path}</dd>
				{archiveVersion && <><dt>Analysis archive</dt><dd>ATR v{archiveVersion}{archiveVersion < 5 && " · rebuilt from source"}</dd></>}
				<dt>Source format</dt><dd>KTRF (0x4652544b) · v{session.version}</dd>
				<dt>Trace size</dt><dd>{formatBytes(session.file_bytes)}</dd>
				<dt>Target PID</dt><dd>{session.target_pid}</dd>
				<dt>Module</dt><dd>{session.module_name}</dd>
				<dt>Module base</dt><dd>{hex64(session.module_base)}</dd>
				<dt>Entry PC</dt><dd>{hex64(session.entry_pc)}</dd>
			</dl>
			{capture && <>
				<h3>Recording · {capture.integrity}</h3>
				<dl>
					<dt>Indexed rows</dt><dd>{number(session.loaded_steps)}</dd>
					<dt>Clock</dt><dd>{number(session.meta?.cntfrq ?? capture.subset?.cntfrq)} Hz</dd>
					{capture.subset && <><dt>Subset</dt><dd>{number(capture.subset.steps)} steps · source {capture.subset.source_integrity}{capture.subset.limited && " · limited"}</dd></>}
					<dt>Capture steps</dt><dd>{number(status?.total_steps)}</dd>
					<dt>Stop reason</dt><dd>{reason[stats?.stop_reason ?? 0] ?? "Unknown"}</dd>
					<dt>Result flags</dt><dd>{capture.result_flags === null ? "Unknown" : "0x" + capture.result_flags.toString(16)}</dd>
					<dt>Dropped records</dt><dd>{dropped} · snapshots {number(capture.dropped_snap)}
						{!status && session.meta && <small>{dropDetail}</small>}
					</dd>
					<dt>Skipped</dt><dd>Atomic {number(status?.atomic_skips)} · external {number(status?.ext_skips)}</dd>
					<dt>Body bytes</dt><dd>Produced {number(stats?.produced_bytes)} · written {number(capture.written_bytes)}</dd>
					<dt>Failures</dt><dd>Slots {number(stats?.slot_failures)} · records {number(stats?.record_errors)} · loop breaks {number(stats?.loop_breaks)}</dd>
				</dl>
				<h3>Capture settings</h3>
				<dl>
					{config.map(([label, value, detail]) => <div key={label} className="contents">
						<dt>{label}</dt><dd>{value}<small>{detail}</small></dd>
					</div>)}
				</dl>
			</>}
			<h3>Executable ranges <span className="text-muted">({session.ranges.length})</span></h3>
			<ol className="font-mono-code">
				{session.ranges.map((r, i) => <li key={i}>
					<span>{i}</span>
					<span>{hex64(r.start)} – {hex64(r.end)}</span>
					<span>{formatBytes(Number(BigInt(r.end) - BigInt(r.start)))}</span>
				</li>)}
			</ol>
		</div>
	</SurfaceDialog>;
}
