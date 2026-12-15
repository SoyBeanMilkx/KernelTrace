import { Spinner } from "../chrome/Progress";
import { FitButton } from "../chrome/FitText";
import { Channel, invoke } from "../lib/invoke";
import { useEffect, useRef, useState } from "react";
import { DialogHeader, SurfaceDialog } from "../chrome/SurfaceDialog";
import { chooseTracePath, closeKtrFile, openTraceFile } from "../lib/client";
import { GitCompareArrows } from "lucide-react";
import { TraceSide } from "./TraceSide";
import { FunctionResult, PathResult } from "./DiffResults";
import type { LoadedWorkspace } from "../lib/types";
import { useIndexStatus } from "../state/fileIndex";
import { nextJob, selectThread, stepRange, type Diff, type FunctionDelta, type Selection } from "./model";

interface Props {
	base: LoadedWorkspace; initialTid: number | null; visible: boolean;
	onHide: () => void; onEnd: () => void; onReplace: () => void;
	onJump: (file: LoadedWorkspace, tid: number, step: number) => void;
}

const empty: Selection = { start: "0", end: "" };

export function TraceDiff({ base, initialTid, visible, onHide, onEnd, onReplace, onJump }: Props) {
	const [peer, setPeer] = useState<LoadedWorkspace | null>(null);
	const [left, setLeft] = useState<Selection>({ ...empty, tid: initialTid ?? undefined });
	const [right, setRight] = useState<Selection>(empty);
	const [includeCode, setIncludeCode] = useState(false);
	const [result, setResult] = useState<Diff | null>(null);
	const [ranking, setRanking] = useState<FunctionDelta[] | null>(null);
	const [resultView, setResultView] = useState<"path" | "functions">("path");
	const [busy, setBusy] = useState("");
	const [error, setError] = useState("");
	const [progress, setProgress] = useState("");
	const leftStatus = useIndexStatus(base.file?.id, setError), rightStatus = useIndexStatus(peer?.file?.id, setError);
	const threadA = selectThread(leftStatus?.threads ?? [], left.tid, base.session.target_pid);
	const threadB = selectThread(rightStatus?.threads ?? [], right.tid, rightStatus?.threads.some(t => t.tid === threadA?.tid) ? threadA?.tid : peer?.session.target_pid);
	const a = stepRange(left, threadA), b = stepRange(right, threadB);
	const token = useRef<number | null>(null);
	const peerId = useRef<number | undefined>(undefined);
	const mounted = useRef(true);
	function cancel() {
		if (token.current !== null) void invoke("cancel_trace_diff", { token: token.current }).catch(() => {});
		token.current = null;
	}
	useEffect(() => {
		mounted.current = true;
		return () => {
			mounted.current = false;
			cancel();
			if (peerId.current !== undefined) void closeKtrFile(peerId.current).catch(() => {});
		};
	}, []);
	async function choose() {
		setBusy("Opening"); setError("");
		try {
			const path = await chooseTracePath();
			if (!path || !mounted.current) return;
			let loaded: LoadedWorkspace;
			if (path === base.session.path) {
				loaded = base;
				if (peerId.current !== undefined) await closeKtrFile(peerId.current);
				peerId.current = undefined;
			} else {
				loaded = await openTraceFile(path, undefined, base.file!.id);
				if (!mounted.current) { await closeKtrFile(loaded.file!.id); return; }
				peerId.current = loaded.file!.id;
			}
			if (!mounted.current) return;
			onReplace();
			setPeer(loaded); setRight(empty); setResult(null); setRanking(null);
		} catch (e) { if (mounted.current) setError(String(e)); }
		finally { if (mounted.current) setBusy(""); }
	}
	async function run(profile: boolean) {
		if (!peer || !a || !b || busy || token.current !== null) return;
		const job = nextJob();
		token.current = job;
		setBusy(profile ? "Comparing functions" : "Comparing paths"); setError(""); setProgress("");
		try {
			const ids = [base.file!.id, peer.file!.id];
			if (profile) {
				const data = await invoke<FunctionDelta[]>("compare_functions", { token: job, ids, tids:[a.tid,b.tid] });
				if (token.current === job) { setRanking(data); setResultView("functions"); }
			} else {
				const channel = new Channel<{compared:number;total:number}>(p => {
					if (token.current === job) setProgress(p.compared.toLocaleString()+" / "+p.total.toLocaleString());
				});
				const data = await invoke<Diff>("compare_traces", { token:job, includeCode, left:{id:ids[0],...a}, right:{id:ids[1],...b}, progress:channel });
				if (token.current === job) { setResult(data); setResultView("path"); }
			}
		} catch (e) { if (token.current === job) setError(String(e)); }
		finally { if (token.current === job) { token.current = null; setBusy(""); } }
	}
	if (!visible) return null;
	const jumpA = (s: number) => onJump(base,threadA!.tid,s);
	const jumpB = (s: number) => onJump(peer!,threadB!.tid,s);
	function change(fn: (s: Selection) => void, s: Selection) { fn(s); setRanking(null); setResult(null); setError(""); }
	const disabled = !!busy || !a || !b;
	return <SurfaceDialog label="Trace Diff" className="diff-dialog" onDismiss={onHide}>
		<DialogHeader title="Trace Diff" icon={<GitCompareArrows size={21} strokeWidth={1.7} aria-hidden="true"/>} onClose={onHide}/>
		<div className="diff-body">
			<div className="diff-sources">
				<TraceSide label="Left" file={base} selection={left} status={leftStatus} thread={threadA} disabled={!!busy} change={s => change(setLeft, s)}/>
				<TraceSide label="Right" file={peer} selection={right} status={rightStatus} thread={threadB} disabled={!!busy} change={s => change(setRight, s)} choose={() => void choose()}/>
			</div>
			<label className="diff-option">
				<md-switch aria-label="Include instruction-byte differences" selected={includeCode} disabled={!!busy}
					onInput={e => { setIncludeCode(e.currentTarget.selected); setResult(null); }}/>
				<span>Include instruction-byte differences</span>
			</label>
			{(error || (rightStatus?.done && !rightStatus.error && (!a || !b))) &&
				<p className="diff-error" role="alert">{error || "Choose a valid step range on both sides."}</p>}
			{busy && <div className="diff-job"><span role="status"><Spinner/>{busy} {progress}</span>
				{token.current !== null && <md-text-button onClick={() => { cancel(); setBusy(""); }}>Cancel scan</md-text-button>}</div>}
			{result && ranking && <div className="diff-views segments" role="group" aria-label="Comparison results">
				<FitButton type="button" aria-pressed={resultView === "path"} onClick={() => setResultView("path")}>Path difference</FitButton>
				<FitButton type="button" aria-pressed={resultView === "functions"} onClick={() => setResultView("functions")}>Function counts</FitButton>
			</div>}
			{result && (!ranking || resultView === "path") && <PathResult left={{file:base.file!.id,tid:threadA!.tid}} right={{file:peer!.file!.id,tid:threadB!.tid}} result={result} jumpA={jumpA} jumpB={jumpB}/>}
			{ranking && (!result || resultView === "functions") && <FunctionResult ranking={ranking} jumpA={jumpA} jumpB={jumpB}/>}
		</div>
		<footer className="diff-footer">
			<md-text-button className="diff-end" onClick={onEnd}>End comparison</md-text-button>
			<md-filled-tonal-button disabled={disabled} onClick={() => void run(true)}>Compare thread functions</md-filled-tonal-button>
			<md-filled-button disabled={disabled} onClick={() => void run(false)}>Find first difference</md-filled-button>
		</footer>
	</SurfaceDialog>;
}
