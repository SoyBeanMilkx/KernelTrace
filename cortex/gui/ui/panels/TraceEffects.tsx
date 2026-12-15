import { compactFunctionName, eventBadges, formatBytes, hexCompact } from "../lib/format";
import type { TraceStep } from "../lib/types";
import { SelectableAction } from "../workbench/SelectableAction";
import { accessRanges } from "./StepAccesses";

interface Props {
	row: TraceStep;
	onInspect: (address: bigint, size: number) => void;
}

export function TraceEffects({ row, onInspect }: Props) {
	const ranges = accessRanges(row.mem);
	const range = ranges[0];
	const memory = range?.first;
	const snapshot = memory?.kind === "snapshot";
	const size = range?.count > 1 ? range.size : 0;
	const { call_target: target, svc } = row;
	const badges = eventBadges(row.flags).map(badge => <span key={badge.label}
		className={`rounded-md px-1.5 py-0.5 text-badge font-medium leading-none ${badge.cls}`}>{badge.label}</span>);
	const registerEvent = !memory && !target && !svc && row.deltas.length > 0;
	return <div className="trace-effects">
		{memory && <SelectableAction className="trace-effect trace-access rounded text-body transition hover:text-ink"
			data-wide-address={memory.addr.length > 14 ? "full" : memory.addr.length > 12 ? "long" : undefined}
			title={size ? `Snapshot · ${size.toLocaleString()} B at ${memory.addr}` : undefined}
			onClick={e => {
				e.stopPropagation();
				onInspect(BigInt(memory.addr), size);
			}}>
			<span>[{hexCompact(memory.addr)}]</span>
			<span className={memory.kind === "write" ? "text-(color:--cortex-memory-write-color)" : "text-(color:--cortex-memory-read-color)"}>
				{snapshot ? "" : memory.kind === "write" ? "<=" : "=>"}
			</span>
			<span className="trace-value text-ink">
				<span>
					{snapshot && <span className="text-(color:--cortex-memory-read-color)">Snapshot </span>}
					{size ? formatBytes(size) : memory.value === null ? "?" : hexCompact(memory.value)}
				</span>
				{ranges.length > 1 && <span className="trace-extra text-dim">+{ranges.length - 1}</span>}
			</span>
		</SelectableAction>}
		{target && <span className="trace-target flex items-center gap-1 text-muted">
			-&gt; <span title={target} className={`truncate rounded px-1.5 leading-4 ${row.call_is_external
				? "bg-external-surface text-external" : "bg-call-surface text-call"}`}>{compactFunctionName(target)}</span>
		</span>}
		{svc && <span className="trace-effect text-event">
			<span title={svc.name} className="truncate">svc#{svc.number} {svc.name}</span>
			{svc.ret !== null && <><span>=</span><span>{String(BigInt(svc.ret))}</span></>}
		</span>}
		{row.deltas.slice(0, 2).map((delta, index) => <span key={delta.index} className="trace-effect trace-register text-ink">
			<span className="text-body">{delta.name}</span>
			<span className="text-dim">=</span>
			<span className="trace-value">{hexCompact(delta.after)}{registerEvent && index === 0 && badges}</span>
		</span>)}
		{!registerEvent && badges}
	</div>;
}
