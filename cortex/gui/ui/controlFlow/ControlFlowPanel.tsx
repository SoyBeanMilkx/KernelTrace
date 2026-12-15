import { Spinner } from "../chrome/Progress";
import { CallScope } from "../chrome/CallScope";
import { useNotebook } from "../analysis/Notebook";
import { FitButton } from "../chrome/FitText";
import { useControlFlowCache } from "./workspace";
import { useEffect, useMemo, useState } from "react";
import type { CallNode } from "../lib/types";
import type { Block } from "./analysis";
import { ControlDependencies } from "./ControlDependencies";
import { StatsTable } from "./StatsTable";
import { Diagram, location } from "./Diagram";
import type { RoutedGraph } from "./routes";

const modes = ["Graph", "Loops", "Hotspots", "Control deps"] as const;

interface Props {
	call: CallNode; base: string; hz?: number;
	lost: boolean; visible: boolean; onJump: (step: number) => void;
}

export function ControlFlowPanel({ call, base, hz, lost, visible, onJump }: Props) {
	const notebook = useNotebook();
	const cache = useControlFlowCache();
	const [loaded, setLoaded] = useState<{ cache: typeof cache; graph?: RoutedGraph; error?: string }>();
	const [mode, setMode] = useState<typeof modes[number]>("Graph");
	const graph = cache.peek(call.tid, call.id) ?? (loaded?.cache === cache ? loaded.graph : undefined);
	const error = loaded?.cache === cache ? loaded.error : undefined;
	useEffect(() => {
		if (!visible) return;
		let active = true;
		void cache.get(call.tid, call.id).then(graph => {
			if (active) setLoaded({ cache, graph });
		}, error => {
			if (active) setLoaded({ cache, error: String(error) });
		});
		return () => { active = false; };
	}, [visible, cache, call.tid, call.id]);
	const ranked = useMemo(() => mode === "Hotspots" && graph ? graph.blocks.slice().sort((a,b) => b.instructions - a.instructions || a.first - b.first) : [], [mode, graph]);
	const jump = (b: Block) => onJump(b.first);
	const address = (b: Block) => <button className="cfg-jump" title={`Jump to first visit #${b.first}`} onClick={() => jump(b)}>{location(b.pc, base)}</button>;
	const tools = <div className="segments" aria-label="Control flow analysis">
			{modes.map(m => <FitButton key={m} aria-pressed={mode === m} onClick={() => setMode(m)}>{m}</FitButton>)}
	</div>;
	return <section className="cfg-panel">
		<header><strong title={notebook.name(call)}>{notebook.name(call)}</strong><span>T{call.tid} · call #{call.id}</span><CallScope /></header>
		{!graph ? error ? <p role="alert">{error}</p> : <div className="cfg-loading graph-paper" role="status">
			<div className="wait-delayed"><Spinner/><span>Loading control flow…</span></div>
		</div> : <>
			<div className="cfg-totals">{graph.blocks.length.toLocaleString()} blocks · {graph.edges.length.toLocaleString()} edges · {graph.instructions.toLocaleString()} instructions</div>
			{lost && <p>Partial recording. Counts cover observed instructions only.</p>}
			{mode === "Graph" && graph.blocks.length > 0 ? <Diagram graph={graph} base={base} jump={jump} tools={tools}/> : <>
				<div className="cfg-tools">{tools}</div>
				{!graph.blocks.length ? <p>No function-body instructions recorded for this call.</p>
					: mode === "Control deps" ? <ControlDependencies graph={graph} tid={call.tid} base={base} jump={onJump}/>
					: mode === "Loops" ? (graph.loops.length ? <StatsTable key="loops" columns={4} count={graph.loops.length}
						header={<><th>Header</th><th>Latch blocks</th><th>Header visits</th><th>Back-edge traversals</th></>}
						cells={i => {
							const loop = graph.loops[i];
							return <><td>{address(graph.blocks[loop.header])}{!loop.natural && <small>Multi-entry cycle</small>}</td>
								<td>{loop.latches.map(id => <span key={id}>{address(graph.blocks[id])} </span>)}</td>
								<td>{graph.blocks[loop.header].hits.toLocaleString()}</td><td>{loop.traversals.toLocaleString()}</td></>;
						}}/> : <p>No loop back edges observed in this call.</p>)
					: <StatsTable key="hotspots" columns={5} count={ranked.length}
						header={<><th>Block</th><th>Visits</th><th>Instructions</th><th>Share</th><th title="Sum of observed intervals between adjacent steps of this call. Includes scheduling time.">Observed interval</th></>}
						cells={i => {
							const b = ranked[i];
							return <><td>{address(b)}</td><td>{b.hits.toLocaleString()}</td><td>{b.instructions.toLocaleString()}</td>
								<td>{(100 * b.instructions / graph.instructions).toFixed(1)}%</td>
								<td title={b.timed.toLocaleString() + " timed transitions"}>{!b.timed ? "—" : hz ? (1000 * b.ticks / hz).toLocaleString(undefined, { maximumFractionDigits: 3 }) + " ms" : b.ticks.toLocaleString() + " ticks"}</td></>;
						}}/>}
			</>}
		</>}
	</section>;
}
