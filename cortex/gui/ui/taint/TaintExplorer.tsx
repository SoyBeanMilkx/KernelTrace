import { FitButton } from "../chrome/FitText";
import { ArrowRight, ChevronLeft, ChevronRight, Workflow } from "lucide-react";
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { DialogHeader, SurfaceDialog } from "../chrome/SurfaceDialog";
import { useOpenSlice } from "./SliceDialog";
import { REG_NAMES } from "../lib/types";
import { useTaintScan, type Start } from "./useTaintScan";

interface Props {
	id: number; start: Start; visible: boolean; onJump: (step: number) => void; onClose: () => void;
}

export function TaintExplorer(props: Props) {
	const [forward, setForward] = useState(props.start.forward);
	const [after, setAfter] = useState(props.start.after);
	const request = useMemo(() => ({ ...props.start, forward, after }), [props.start, forward, after]);
	return <Run key={Number(forward) * 2 + Number(after)} {...props} start={request} setForward={setForward} setAfter={setAfter} />;
}

function Run({ id, start, visible, onJump, onClose, setForward, setAfter }: Props & {
	setForward: (forward: boolean) => void; setAfter: (after: boolean) => void;
}) {
	const scan = useTaintScan(id, start);
	const exportSlice = useOpenSlice();
	const list = useRef<HTMLDivElement>(null);
	const scroll = useRef(0);
	const [links, setLinks] = useState({ edge: "", offset: 0 });
	const seed = start.seed;
	const name = seed.kind === "memory" ? `${seed.address} · ${seed.length} B`
		: seed.width === 4 && seed.register < 31 ? "W" + seed.register : REG_NAMES[seed.register];
	useLayoutEffect(() => {
		if (!visible) return;
		const frame = requestAnimationFrame(() => { if (list.current) list.current.scrollTop = scroll.current; });
		return () => cancelAnimationFrame(frame);
	}, [visible, scan.page]);
	function go(step: number) {
		scroll.current = list.current?.scrollTop ?? 0;
		scan.pause();
		onJump(step);
	}
	function show(page: number) { scroll.current = 0; scan.setPage(page); }
	if (!visible) return null;
	return <SurfaceDialog label="Taint analysis" className="references-dialog taint-dialog" onDismiss={onClose}>
		<DialogHeader title="Taint analysis" icon={<Workflow size={21} />} onClose={onClose} />
		<div className="reference-tools">
			<strong className="font-mono-code">{name}</strong><span className="font-mono-code text-muted">T{start.tid} · #{start.step}</span>
			<div className="segments" aria-label="Propagation direction">
				<FitButton aria-pressed={!start.forward} onClick={() => setForward(false)}>Backward</FitButton>
				<FitButton aria-pressed={start.forward} onClick={() => setForward(true)}>Forward</FitButton>
			</div>
			<div className="segments" aria-label="Seed value at">
				<FitButton aria-pressed={!start.after} onClick={() => setAfter(false)}>Before step</FitButton>
				<FitButton aria-pressed={start.after} onClick={() => setAfter(true)}>After step</FitButton>
			</div>
		</div>
		<p className="taint-scope text-muted">Current thread · value dependencies. Address uses end at the access. Arithmetic may depend on the whole operand.</p>
		<div className="reference-results" ref={list} aria-label="Dependency chain">
			{(scan.pages[scan.page] ?? []).map(node => <article key={node.step} className="taint-node">
				<button className="taint-node-head" onClick={() => go(node.step)} title={node.pc + " · " + node.function}>
					<span className="text-accent">#{node.step}</span><strong>{node.instruction}</strong><span className="text-muted">{node.function}</span>
				</button>
				{node.edges.map((edge, index) => {
					const key = node.step + "/" + index;
					const offset = links.edge === key ? links.offset : 0;
					return <div key={index} className="taint-edge">
						<code>{edge.from}</code><ArrowRight size={12} /><code>{edge.to}</code>
						{edge.relation && <span className="text-muted">{edge.relation}</span>}
						<span className="text-muted">{start.forward ? "from" : "used by"}</span>
						{offset > 0 && <button aria-label="Previous linked steps" onClick={() => setLinks({ edge: key, offset: offset - 8 })}><ChevronLeft size={12} /></button>}
						{edge.via.slice(offset, offset + 8).map(step => step === null ? <span key="seed">selection</span>
							: <button key={step} title="Jump to linked instruction" onClick={() => go(step)}>#{step}</button>)}
						{offset + 8 < edge.via.length && <button aria-label="More linked steps" onClick={() => setLinks({ edge: key, offset: offset + 8 })}>+{edge.via.length - offset - 8}</button>}
					</div>;
				})}
			</article>)}
			{!scan.pages.length && <p role="status">{scan.error || (scan.busy ? "Tracing dependencies…" : scan.stop ? "No dependent instructions in this range." : "Paused.")}</p>}
		</div>
		<footer className="reference-tools">
			<div className="mr-auto text-muted" role="status">
				{scan.error || scan.stop?.reason || (scan.busy ? "Scanning" : "Scanned")} · {scan.scanned.toLocaleString()} steps
				{scan.stop?.step != null && <button className="text-action" onClick={() => go(scan.stop!.step!)}>#{scan.stop.step}</button>}
			</div>
			{exportSlice && <button className="text-action" onClick={() => { scan.pause(); exportSlice(start); }}>Export slice…</button>}
			{scan.pages.length > 0 && <span>{scan.page + 1} / {scan.pages.length}</span>}
			{scan.page > 0 && <button className="text-action" aria-label="Previous dependencies" onClick={() => show(scan.page - 1)}><ChevronLeft size={15} /></button>}
			{scan.page + 1 < scan.pages.length ? <button className="text-action" aria-label="Next dependencies" onClick={() => show(scan.page + 1)}><ChevronRight size={15} /></button>
				: scan.busy ? <button className="text-action" onClick={scan.pause}>Pause</button>
				: !scan.error && !scan.stop && <button className="text-action" onClick={() => { scroll.current = 0; scan.more(); }}>Continue</button>}
		</footer>
	</SurfaceDialog>;
}
