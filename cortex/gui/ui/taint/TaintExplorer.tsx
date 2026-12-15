import { CallList, GROUP_PAGE, NodeList, groupByCall, quantity } from "./DependencyList";
import { TaintSummary } from "./TaintSummary";
import { FitButton } from "../chrome/FitText";
import { ChevronLeft, ChevronRight, Workflow } from "lucide-react";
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
	const [grouped, setGrouped] = useState(false);
	const [groupPage, setGroupPage] = useState<number | null>(0);
	const [expanded, setExpanded] = useState(new Map<number, number>());
	const groups = useMemo(() => grouped ? groupByCall(scan.pages) : [], [grouped, scan.pages]);
	const pages = grouped ? Math.ceil(groups.length / GROUP_PAGE) : scan.pages.length;
	const page = grouped ? groupPage ?? Math.max(0, pages - 1) : scan.page;
	function setLimit(key: number, limit: number) {
		setExpanded(previous => {
			const next = new Map(previous);
			if (limit) next.set(key, limit);
			else next.delete(key);
			return next;
		});
	}
	const seed = start.seed;
	const name = seed.kind === "memory" ? `${seed.address} · ${seed.length} B`
		: seed.width === 4 && seed.register < 31 ? "W" + seed.register : REG_NAMES[seed.register];
	useLayoutEffect(() => {
		if (!visible) return;
		const frame = requestAnimationFrame(() => { if (list.current) list.current.scrollTop = scroll.current; });
		return () => cancelAnimationFrame(frame);
	}, [visible, page, grouped]);
	function go(step: number) {
		scroll.current = list.current?.scrollTop ?? 0;
		scan.pause();
		onJump(step);
	}
	function show(next: number) {
		scroll.current = 0;
		if (grouped) setGroupPage(next);
		else scan.setPage(next);
	}
	function view(byCall: boolean) {
		if (byCall === grouped) return;
		scroll.current = 0;
		setGrouped(byCall);
	}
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
		<TaintSummary summary={scan.summary} stop={scan.stop} busy={scan.busy} error={scan.error} forward={start.forward} go={go} />
		<div className="reference-tools taint-view">
			<div className="segments" aria-label="Dependency view">
				<FitButton aria-pressed={!grouped} onClick={() => view(false)}>Nodes</FitButton>
				<FitButton aria-pressed={grouped} onClick={() => view(true)} title="Group consecutive nodes from the same call">By call</FitButton>
			</div>
			<span className="text-muted">{quantity(scan.scanned, "step")} scanned</span>
		</div>
		<div className="reference-results" ref={list} aria-label="Dependency chain">
			{grouped ? <CallList groups={groups.slice(page * GROUP_PAGE, (page + 1) * GROUP_PAGE)}
				forward={start.forward} go={go} expanded={expanded} setLimit={setLimit} />
				: <NodeList nodes={scan.pages[page] ?? []} forward={start.forward} go={go} />}
			{!pages && <p>{scan.error ? "No results available." : scan.busy ? "Tracing dependencies…" : scan.stop ? "No dependent instructions in this range." : "Paused."}</p>}
		</div>
		<footer className="reference-tools">
			<span className="taint-scope mr-auto text-muted">Current thread · Value dependencies only. Address uses end at the access. Arithmetic may depend on the whole operand.</span>
			{exportSlice && <button className="text-action" onClick={() => { scan.pause(); exportSlice(start); }}>Export slice…</button>}
			{pages > 1 && <div className="inspection-pages">
				<button className="text-action" disabled={!page} aria-label="Previous dependencies" onClick={() => show(page - 1)}><ChevronLeft size={15} /></button>
				<span>{page + 1} / {pages}</span>
				<button className="text-action" disabled={page + 1 >= pages} aria-label="Next dependencies" onClick={() => show(page + 1)}><ChevronRight size={15} /></button>
			</div>}
			{scan.busy ? <button className="text-action" onClick={scan.pause}>Pause</button>
				: !scan.error && !scan.stop && page + 1 >= pages && <button className="text-action" onClick={() => {
					scroll.current = 0;
					setGroupPage(null);
					scan.more();
				}}>Continue</button>}
		</footer>
	</SurfaceDialog>;
}
