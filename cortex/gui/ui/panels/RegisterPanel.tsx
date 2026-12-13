import { Confidence } from "../chrome/Confidence";
import { keyboardContextMenu, useContextMenu } from "../chrome/ContextMenu";
import { useOpenReferences } from "../references/ReferenceWorkspace";
import type { HexWord } from "../lib/types";
import { SelectableAction } from "../workbench/SelectableAction";
import { Binary, Check, Copy, ListTree } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import { decodePstateFlags, hex64, hexCompact, rawHex12 } from "../lib/format";
import { REC_FLAG_FULL_REGS, REG_NAMES, TraceStep } from "../lib/types";

import { CallInspection } from "./CallInspection";
import { demoInspection } from "../lib/demoInspection";

interface RegisterPanelProps {
	fileId?: number;
	row: TraceStep | null;
	selectedStep: number;
	pending: boolean;
	onInspectMemory?: (addr: bigint, size?: number) => void;
}

function isInspectableAddr(index: number, val: HexWord): boolean {
	return index !== 32 && BigInt(val) >= 0x1000n;
}

export function RegisterPanel({ row, selectedStep, pending, fileId, onInspectMemory }: RegisterPanelProps) {
	const openReferences = useOpenReferences();
	const menu = useContextMenu();
	const [copiedReg, setCopiedReg] = useState<number | null>(null);

	const changesRef = useRef<HTMLElement>(null);
	useLayoutEffect(() => {
		if (changesRef.current) changesRef.current.scrollTop = 0;
	}, [fileId, row?.tid, row?.step]);

	function copyValue(index: number, val: HexWord) {
		void navigator.clipboard?.writeText(hex64(val));
		setCopiedReg(index);
		window.setTimeout(() => setCopiedReg(null), 900);
	}

	if (!row) {
		return (
			<aside className="flex h-full w-full flex-col bg-subtle p-4 text-xs text-dim">
				{pending ? `正在读取第 ${selectedStep} 步…` : "暂无寄存器数据"}
			</aside>
		);
	}

	const changedSet = new Set(row.deltas.map((d) => d.index));
	const pstate = Number(BigInt.asUintN(32, BigInt(row.regs[32] ?? 0)));

	return (
		<aside aria-busy={pending}
			style={{ fontSize: "var(--cortex-code-size)" }}
			className="flex h-full min-h-0 w-full flex-col bg-panel"
		>
			<div className="shrink-0 border-b border-divider bg-panel px-3 py-2">
				<div className="flex items-center justify-between text-[11px] text-muted">
					<span className="font-semibold text-[13px] text-ink">Step #{row.step}</span>
					{row.step !== selectedStep && <span className="text-muted">{pending ? "读取中" : "无法读取"} #{selectedStep}</span>}
					<span className="font-mono-code">
						CPU {row.cpu} · {decodePstateFlags(pstate)}
					</span>
				</div>
				<div className="mt-0.5 font-mono-code text-xs text-ink">
					<span>{row.mnemonic}</span>{" "}
					<span className="text-body">{row.operands}</span>
				</div>
				<div className="mt-0.5 flex justify-between font-mono-code text-[10.5px] text-dim">
					<span>{hex64(row.pc)}</span>
					<span>ts {row.timestamp}</span>
				</div>
			</div>

			<div className="flex min-h-0 flex-1 flex-col">
				{(row.deltas.length > 0 || row.mem.length > 0 || row.svc !== null) && (
					<section ref={changesRef} aria-label="Step changes" tabIndex={0}
						className="max-h-[45%] min-h-0 overflow-y-auto overscroll-contain space-y-1.5 border-b border-divider bg-subtle px-2.5 py-2 text-[11px]">
						{row.deltas.length > 0 && (
							<div className="space-y-0.5 font-mono-code">
								<span>Changes · <Confidence level="derived" /></span>
								{row.deltas.map((d) => (
									<div key={d.index} className="flex items-center justify-between">
										<span className="text-accent">{d.name}</span>
										<span className="min-w-0 break-all pl-2 text-right text-muted">
											{hexCompact(d.before)} -&gt;{" "}
											<span className="text-ink">{hexCompact(d.after)}</span>
										</span>
									</div>
								))}
							</div>
						)}

						{row.mem.length > 0 && (
							<div className="space-y-0.5 font-mono-code">
								{row.mem.map((m, i) => (
									<SelectableAction
										key={i}
										onClick={() => onInspectMemory?.(BigInt(m.addr), 0)}
										className="flex w-full flex-wrap items-center justify-between gap-x-2 rounded bg-tone px-2 py-1 text-left transition hover:bg-hover"
									>
										<span className="text-body">
											<span className="font-semibold text-body">
												{m.kind} · {m.size} B
											</span>{" "}
											{hexCompact(m.addr)}
										</span>
										<Confidence level={m.confidence} />
										<span className="text-ink">{m.value === null ? "?" : hexCompact(m.value)}</span>
									</SelectableAction>
								))}
							</div>
						)}

						{row.svc && <section aria-label="System call details">
							<strong className="text-event">svc#{row.svc.number} {row.svc.name}</strong>
							<CallInspection key={row.tid + "/" + row.step} fileId={fileId} tid={row.tid} target={{ svc: row.step }}
								fallback={() => demoInspection(row.svc!)} />
						</section>}
					</section>
				)}

				<div className="table-heading flex shrink-0 flex-wrap items-center justify-between gap-x-2 px-3 py-1.5 text-[10px] font-semibold uppercase tracking-wider text-muted">
					<span>Before step · <Confidence level={row.flags & REC_FLAG_FULL_REGS ? "observed" : "derived"} /></span>
					<span>{openReferences ? "Name · refs / Value · memory" : "Value · memory"}</span>
				</div>

				<section aria-label="Register values" tabIndex={0} className="register-values min-h-0 flex-1 overflow-y-auto overscroll-contain bg-panel p-1.5 font-mono-code text-[10.5px]">
					<div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,154px),1fr))] gap-x-2 gap-y-0.5">
						{REG_NAMES.map((name, idx) => {
							const val = row.regs[idx] ?? "0x0";
							const changed = changedSet.has(idx);
							const copied = copiedReg === idx;
							const canInspect = !!onInspectMemory && isInspectableAddr(idx, val);

							return (
								<div key={name} onKeyDown={keyboardContextMenu} onContextMenu={e => menu(e, [
									{ icon: Copy, label: "Copy value", run: () => copyValue(idx, val) },
									canInspect && { icon: Binary, label: "Show in Memory", run: () => onInspectMemory?.(BigInt(val), 1) },
									openReferences && { icon: ListTree, label: "Register references…", run: () => openReferences({ panel: "registers", tid: row.tid, step: row.step, register: idx }) },
								])} className={`flex min-w-0 items-center justify-between rounded-xs px-1.5 py-0.5 text-left transition ${
										changed
											? "bg-chosen text-accent hover:bg-hover"
											: "text-ink hover:bg-hover"
									}`}
								>
									<button type="button" className="register-operand w-8 shrink-0 text-left"
										title={openReferences ? name + " · source / uses / taint" : "Copy register value"}
										onClick={() => openReferences ? openReferences({ panel: "registers", tid: row.tid, step: row.step, register: idx }) : copyValue(idx, val)}>
										{copied ? <Check className="inline h-3 w-3" /> : name}
									</button>
									<SelectableAction className="min-w-0 flex-1 truncate text-right" onClick={() => {
										if (canInspect) {
											onInspectMemory?.(BigInt(val), 1);
										} else {
											copyValue(idx, val);
										}
									}}
									onDoubleClick={() => copyValue(idx, val)}
									title={
										canInspect
											? `${name} = ${hex64(val)} · Show in Memory`
											: `${name} = ${hex64(val)} (Click: Copy)`
									}>
										{rawHex12(val)}
									</SelectableAction>
								</div>
							);
						})}
					</div>
				</section>
			</div>
		</aside>
	);
}
