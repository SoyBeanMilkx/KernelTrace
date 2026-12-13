import { ChoiceField } from "../chrome/ChoiceField";
import { FitInput, FitLabel } from "../chrome/FitText";
import { ArrowRight, FileBox, FolderOpen, FolderPlus, Layers2 } from "lucide-react";
import { formatBytes } from "../lib/format";
import type { IndexStatus, LoadedWorkspace, ThreadSummary } from "../lib/types";
import type { Selection } from "./model";

interface Props {
	label: "Left" | "Right";
	file: LoadedWorkspace | null;
	status?: IndexStatus;
	thread?: ThreadSummary;
	selection: Selection;
	disabled: boolean;
	change: (value: Selection) => void;
	choose?: () => void;
}

function ThreadField({ label, threads, thread, disabled, change }: {
	label: string; threads: ThreadSummary[]; thread: ThreadSummary; disabled: boolean; change: (tid: number) => void;
}) {
	const current = <><Layers2 size={14} aria-hidden="true"/><FitLabel className="font-mono-code">{`T${thread.tid}`}</FitLabel>
		<FitLabel className="diff-thread-count">{`${thread.step_count.toLocaleString()} steps`}</FitLabel></>;
	return <div className="diff-thread">
		{threads.length === 1 ? <>
			<span className="field-label">Thread</span><div className="diff-thread-value">{current}</div>
		</> : <ChoiceField label="Thread" accessibleLabel={label + " thread"} value={thread.tid} disabled={disabled}
			options={threads.map(t => ({ value: t.tid, label: `T${t.tid} · ${t.step_count.toLocaleString()} steps` }))}
			onChange={change}>{current}</ChoiceField>}
	</div>;
}

export function TraceSide({ label, file, status, selection, thread, disabled, change, choose }: Props) {
	const path = file?.session.path;
	const name = path?.split(/[\\/]/).pop();
	return <section className="diff-side" aria-label={label + " trace"}>
		<h3 className="diff-side-title">{label} trace</h3>
		{!file ? <button type="button" className="diff-picker" aria-label="Choose file…" onClick={choose} disabled={disabled}>
			<span className="diff-picker-icon"><FolderPlus size={23} strokeWidth={1.6} aria-hidden="true"/></span>
			<span className="diff-picker-label">Choose comparison file…</span>
			<span className="diff-picker-types">.ktr or .atr</span>
		</button> : <div className="diff-source">
			<div className="diff-file-row">
				<FileBox size={19} strokeWidth={1.6} aria-hidden="true"/>
				<span className="diff-filename" title={path}>{name}</span>
				{choose && <md-icon-button type="button" disabled={disabled} aria-label="Change comparison file" title="Change file…" onClick={choose}>
					<FolderOpen size={16} aria-hidden="true"/>
				</md-icon-button>}
			</div>
			{!status?.done ? <div className="diff-loading" role="status">
				<md-linear-progress value={status?.indexed_bytes ?? 0} max={file.session.file_bytes || 1}
					indeterminate={!status || status.phase === "restoring"} aria-label="Loading trace"/>
				<span>Loading · {formatBytes(status?.indexed_bytes ?? 0)} / {formatBytes(file.session.file_bytes)}</span>
			</div> : status.error ? <p className="diff-error" role="alert">{status.error}</p>
				: !thread ? <p className="diff-notice">No recorded threads.</p> : <>
					<ThreadField label={label} threads={status.threads} thread={thread} disabled={disabled}
						change={tid => change({ tid, start: "0", end: "" })}/>
					<div className="diff-range">
						<label><span className="field-label">From step</span>
							<FitInput className="field-control font-mono-code" aria-label={label + " start step"} inputMode="numeric" value={selection.start}
								disabled={disabled} onChange={e => change({ ...selection, start: e.target.value })}/></label>
						<ArrowRight size={14} aria-hidden="true"/>
						<label><span className="field-label">Through step</span>
							<FitInput className="field-control font-mono-code" aria-label={label + " end step"} inputMode="numeric" value={selection.end}
								placeholder={String(thread.step_count - 1)} disabled={disabled} onChange={e => change({ ...selection, end: e.target.value })}/></label>
					</div>
					{file.session.capture && file.session.capture.integrity !== "complete" && <p className="diff-notice">Recording · {file.session.capture.integrity}</p>}
					{!!file.session.meta?.dropped_records && <p className="diff-notice">{file.session.meta.dropped_records.toLocaleString()} dropped records</p>}
				</>}
		</div>}
	</section>;
}
