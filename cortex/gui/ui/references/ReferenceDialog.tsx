import { Spinner } from "../chrome/Progress";
import { ChoiceField } from "../chrome/ChoiceField";
import { ListTree } from "lucide-react";
import { FitButton } from "../chrome/FitText";
import { invoke } from "../lib/invoke";
import { useEffect, useMemo, useRef, useState } from "react";
import { DialogHeader, SurfaceDialog } from "../chrome/SurfaceDialog";
import { REG_NAMES } from "../lib/types";
import type { Access, Origin, Page, Query } from "./types";

type Cursor = { thread: number; step: number | null };
type Result = { tid: number; page: Page; next: Cursor | null };

export function ReferenceDialog({ id, origin, currentTid, currentStep, threads, onClose, onJump, onTaint }: {
	id: number; origin: Origin; currentTid: number | null; currentStep: number; threads: { tid: number }[]; onTaint?: (forward: boolean, after: boolean, tid: number, step: number) => void; onClose: () => void; onJump: (tid: number, step: number) => void;
}) {
	const [access, setAccess] = useState<Access>("all");
	const [source, setSource] = useState(true);
	const [after, setAfter] = useState(!("register" in origin));
	const [anchor, setAnchor] = useState("register" in origin ? { tid: origin.tid, step: origin.step } : { tid: currentTid, step: currentStep });
	const [scope, setScope] = useState("all");
	const [pages, setPages] = useState<Cursor[]>([]);
	const [result, setResult] = useState<Result | null>(null);
	const [error, setError] = useState("");
	const list = useRef<HTMLDivElement>(null);
	const query = useMemo<Query>(() => "register" in origin
		? { type: "register", register: origin.register, step: origin.step, source, after }
		: { type: "memory", address: origin.address, length: origin.length, access }, [origin, source, after, access]);
	const tids = useMemo(() => "tid" in origin ? [origin.tid]
		: scope === "all" ? threads.map(t => t.tid) : [Number(scope)], [origin, threads, scope]);
	const cursor = pages.at(-1);
	useEffect(() => {
		let live = true;
		setResult(null);
		setError("");
		async function load() {
			let thread = cursor?.thread ?? 0;
			let step = cursor?.step ?? null;
			while (live && thread < tids.length) {
				const tid = tids[thread];
				const page: Page = await invoke("trace_references", { id, tid, query, cursor: step });
				if (!live) return;
				const next = page.next !== null ? { thread, step: page.next }
					: thread + 1 < tids.length ? { thread: thread + 1, step: null } : null;
				if (page.hits.length || !next) {
					setResult({ tid, page, next });
					if (list.current) list.current.scrollTop = 0;
					return;
				}
				thread = next.thread;
				step = next.step;
			}
		}
		void load().catch(e => { if (live) setError(String(e)); });
		return () => { live = false; };
	}, [id, query, tids, cursor]);
	const tid = scope === "all" || Number(scope) === anchor.tid ? anchor.tid : null;
	const title = "register" in origin ? REG_NAMES[origin.register] + " references" : origin.panel === "strings" ? "String cross-references" : "Memory history";
	return <SurfaceDialog label={title} onDismiss={onClose} className="references-dialog">
		<DialogHeader title={title} icon={<ListTree size={21} />} onClose={onClose} />
		<div className="reference-tools">
			{"register" in origin ? <>
				<span className="font-mono-code">T{origin.tid} · #{origin.step}</span>
				<div className="segments" aria-label="Register value at">
					{["Before step", "After step"].map((v, i) => <FitButton key={v} aria-pressed={after === !!i} onClick={() => { setAfter(!!i); setPages([]); }}>{v}</FitButton>)}
				</div>
				<div className="segments" aria-label="Register query">
					{["Source", "Uses"].map((v, i) => <FitButton key={v} aria-pressed={source === !i} onClick={() => { setSource(!i); setPages([]); }}>{v}</FitButton>)}
				</div>
			</> : <>
				<span className="font-mono-code">{origin.address} · {origin.length.toLocaleString()} B</span>
				<div className="segments" aria-label="Memory access type">
					{(["all", "read", "write", "snapshot"] as const).map(v => <FitButton key={v} aria-pressed={access === v} onClick={() => { setAccess(v); setPages([]); }}>{v}</FitButton>)}
				</div>
				{threads.length > 1 && <ChoiceField label="Thread scope" hideLabel value={scope}
					options={[{ value: "all", label: "All threads" }, ...threads.map(t => ({ value: String(t.tid), label: `T${t.tid}` }))]}
					onChange={value => { setScope(value); setPages([]); }} />}
			</>}
		</div>
		<div ref={list} className="reference-results" aria-busy={!result && !error}>
			{error ? <p role="alert">{error}</p> : !result ? <p role="status"><Spinner/>Searching trace…</p>
				: result.page.hits.length ? result.page.hits.map((h, i) => <div key={i} className="reference-entry"><button className="reference-hit" onClick={() => onJump(result.tid, h.step)}>
					<span className="text-accent">{h.kind}</span><span>#{h.step} · T{result.tid}</span><span>{h.instruction}</span>
					<span className="reference-location">{h.pc} · {h.function}{h.access ? ` · ${h.access.address} · ${h.access.size} B · ${h.access.value ?? "?"} · ${h.access.confidence}` : " · derived"}</span>
				</button>
					{onTaint && h.access && <button className="text-action" type="button"
						aria-pressed={tid === result.tid && anchor.step === h.step}
						onClick={() => { setAnchor({ tid: result.tid, step: h.step }); setAfter(h.kind === "Write"); }}>Set origin</button>}
				</div>) : <p>No matching references.</p>}
		</div>
		<footer className="reference-tools">
			<span className="mr-auto text-muted">{result?.page.reason ?? (origin.panel === "strings" ? "References to this byte range across the recording." : "")}</span>
			{onTaint && (tid === null ? <span>Select an origin in this thread</span> : <>
				<span className="font-mono-code">Origin T{tid} · #{anchor.step} · {after ? "after" : "before"}</span>
				{!("register" in origin) && <button type="button" className="text-action" onClick={() => setAfter(!after)}>Use {after ? "before" : "after"}</button>}
				<div className="segments" aria-label="Taint analysis">
					<FitButton onClick={() => onTaint(false, after, tid, anchor.step)}>Backward taint</FitButton>
					<FitButton onClick={() => onTaint(true, after, tid, anchor.step)}>Forward taint</FitButton>
				</div>
			</>)}
			{result && result.page.stop !== null && <button className="text-action font-mono-code" title="Go to this step"
				onClick={() => onJump(result.tid, result.page.stop!)}>#{result.page.stop}</button>}
			{(pages.length > 0 || result?.next) && <>
				<button className="text-action" disabled={!pages.length} onClick={() => setPages(p => p.slice(0, -1))}>Previous</button>
				<button className="text-action" disabled={!result?.next} onClick={() => result?.next && setPages(p => [...p, result.next!])}>Next</button>
			</>}
		</footer>
	</SurfaceDialog>;
}
