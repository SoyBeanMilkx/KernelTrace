import { useMemo, useState } from "react";
import { useOpenSlice } from "../taint/SliceDialog";
import type { Graph } from "./analysis";
import { dependentBlocks, predicateRegister } from "./dependencies";
import { location } from "./Diagram";
import { StatsTable } from "./StatsTable";

export function ControlDependencies({ graph, tid, base, jump }: { graph: Graph; tid: number; base: string; jump: (step: number) => void }) {
	const [selected, select] = useState<number | null>(null);
	const openSlice = useOpenSlice();
	const { blocks, edges, control } = graph;
	const edge = selected === null ? null : edges[control.arms[selected].edge];
	const targets = useMemo(() => edge ? dependentBlocks(control, edge) : [], [control, edge]);
	const addr = (pc: string, step: number) => <button className="cfg-jump" title={`Jump to #${step}`} onClick={() => jump(step)}>{location(pc, base)}</button>;
	if (!control.arms.length) return <p>No control dependence found among the branch outcomes observed in this call.</p>;
	if (!edge) return <>
		<p>Observed control dependencies for this call. Select an outcome to inspect its dependent blocks.</p>
		<StatsTable key="branches" columns={4} count={control.arms.length}
			header={<><th>Branch</th><th>Outcome → target</th><th>Observed</th><th>Dependent blocks</th></>}
			cells={i => {
				const arm = control.arms[i], e = edges[arm.edge];
				return <><td>{addr(blocks[e.from].end, e.step)}</td>
					<td><button className="cfg-jump" onClick={() => select(i)}>{e.kind} → {location(blocks[e.to].pc, base)}</button></td>
					<td>{e.count.toLocaleString()}</td><td>{arm.count.toLocaleString()}</td></>;
			}}/>
	</>;
	const branch = blocks[edge.from], join = blocks[control.postdom[edge.from]], reg = predicateRegister(branch.insn);
	return <>
		<div className="cfg-tools"><button className="text-action" onClick={() => select(null)}>‹ Outcomes</button>
			<span>{addr(branch.end, edge.step)} · {edge.kind} → {location(blocks[edge.to].pc, base)}</span>
			<span>{join ? <>Join {addr(join.pc, join.first)}</> : "Join at recording exit"}</span>
			{openSlice && reg && <button className="text-action" onClick={() => openSlice({ tid, step: edge.step, after: false,
				forward: false, seed: { kind: "register", ...reg } })}>Slice branch input…</button>}
		</div>
		<StatsTable key={selected} columns={2} count={targets.length}
			header={<><th>Directly dependent block</th><th>First visit in call</th></>}
			cells={i => { const b = blocks[targets[i]]; return <><td>{addr(b.pc, b.first)}</td><td>#{b.first}</td></>; }}/>
	</>;
}
