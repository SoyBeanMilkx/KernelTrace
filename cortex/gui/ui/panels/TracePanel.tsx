import { useVirtualizer } from "@tanstack/react-virtual";
import { Search, X } from "lucide-react";
import { useEffect, useRef } from "react";
import { eventBadges, hex32, hexCompact, mnemonicTone } from "../lib/format";
import { CallNode, FilterKind, REC_FLAG_FUNC_RETURN, TraceStep } from "../lib/types";

interface TracePanelProps {
	rows: TraceStep[];
	selectedStep: number;
	selectedCall: CallNode | null;
	filterKind: FilterKind;
	searchQuery: string;
	onSelectStep: (step: number) => void;
	onFilterChange: (kind: FilterKind) => void;
	onSearchChange: (q: string) => void;
	onClearCallScope: () => void;
	onInspectMemory: (addr: number, size: number) => void;
}

const FILTERS: { id: FilterKind; label: string }[] = [
	{ id: "all", label: "All" },
	{ id: "calls", label: "Calls" },
	{ id: "mem", label: "Mem" },
	{ id: "svc", label: "SVC" },
	{ id: "events", label: "Events" },
];

export function TracePanel({
	rows,
	selectedStep,
	selectedCall,
	filterKind,
	searchQuery,
	onSelectStep,
	onFilterChange,
	onSearchChange,
	onClearCallScope,
	onInspectMemory,
}: TracePanelProps) {
	const parentRef = useRef<HTMLDivElement>(null);

	const virtualizer = useVirtualizer({
		count: rows.length,
		getScrollElement: () => parentRef.current,
		estimateSize: () => 25,
		overscan: 20,
	});

	useEffect(() => {
		const idx = rows.findIndex((r) => r.step === selectedStep);
		if (idx >= 0) {
			virtualizer.scrollToIndex(idx, { align: "auto" });
		}
	}, [selectedStep, rows, virtualizer]);

	function handleKeyDown(e: React.KeyboardEvent<HTMLDivElement>) {
		const idx = rows.findIndex((r) => r.step === selectedStep);
		if (idx < 0) {
			return;
		}
		if (e.key === "ArrowDown" && idx + 1 < rows.length) {
			e.preventDefault();
			onSelectStep(rows[idx + 1].step);
		} else if (e.key === "ArrowUp" && idx > 0) {
			e.preventDefault();
			onSelectStep(rows[idx - 1].step);
		}
	}

	return (
		<section
			style={{ fontSize: "var(--cortex-code-size)" }}
			className="flex h-full w-full flex-col bg-white"
		>
			<div className="flex flex-wrap items-center justify-between gap-2 border-b border-[#e2e4e9] bg-[#f8f9fa] px-3 py-1.5">
				<div className="flex min-w-0 flex-1 items-center gap-2">
					<div className="relative flex w-60 max-w-full items-center">
						<Search className="pointer-events-none absolute left-2 h-3.5 w-3.5 text-[#8b919d]" />
						<input
							type="text"
							value={searchQuery}
							onChange={(e) => onSearchChange(e.target.value)}
							placeholder="Filter insn / +off / reg / addr"
							className="w-full rounded bg-[#eceef2] py-1 pl-7 pr-6 font-mono-code text-[11.5px] text-[#111214] placeholder:text-[#9ca2ae] transition focus:bg-white focus:outline-none focus:ring-1 focus:ring-[#c4c8d1]"
						/>
						{searchQuery && (
							<button
								type="button"
								onClick={() => onSearchChange("")}
								className="absolute right-1.5 text-[#8b919d] hover:text-[#111214]"
							>
								<X className="h-3.5 w-3.5" />
							</button>
						)}
					</div>

					<div className="flex items-center gap-0.5">
						{FILTERS.map((f) => (
							<button
								key={f.id}
								type="button"
								onClick={() => onFilterChange(f.id)}
								className={`rounded-xs px-2 py-0.5 text-[11px] transition ${
									filterKind === f.id
										? "bg-[#e5e7ec] text-[#111214]"
										: "text-[#6b707a] hover:bg-[#eff0f3] hover:text-[#111214]"
								}`}
							>
								{f.label}
							</button>
						))}
					</div>
				</div>

				<div className="flex items-center gap-2 text-[11px]">
					{selectedCall && (
						<span className="flex items-center gap-1 rounded bg-[#eceef2] px-2 py-0.5 font-mono-code text-[#111214]">
							<span>{selectedCall.name}</span>
							<button
								type="button"
								onClick={onClearCallScope}
								className="text-[#737984] hover:text-[#111214]"
							>
								<X className="h-3 w-3" />
							</button>
						</span>
					)}
					<span className="font-mono-code text-[#8b919d]">{rows.length} rows</span>
				</div>
			</div>

			<div className="grid grid-cols-[58px_86px_74px_220px_1fr] items-center border-b border-[#e5e7ec] bg-[#fafafa] px-3 py-1 font-mono-code text-[10px] font-semibold uppercase tracking-wider text-[#737984]">
				<span>Step</span>
				<span>Offset</span>
				<span>Insn</span>
				<span>Disassembly</span>
				<span>State / Memory / Calls</span>
			</div>

			<div
				ref={parentRef}
				tabIndex={0}
				onKeyDown={handleKeyDown}
				className="min-h-0 flex-1 overflow-y-auto focus:outline-none"
			>
				{rows.length === 0 ? (
					<div className="flex h-full items-center justify-center text-xs text-[#8b919d]">
						无匹配指令记录
					</div>
				) : (
					<div
						style={{
							height: `${virtualizer.getTotalSize()}px`,
							position: "relative",
							width: "100%",
						}}
					>
						{virtualizer.getVirtualItems().map((vRow) => {
							const row = rows[vRow.index];
							const isSelected = row.step === selectedStep;
							const labels = eventBadges(row.flags);
							const isFuncRet = (row.flags & REC_FLAG_FUNC_RETURN) !== 0;

							return (
								<div
									key={row.step}
									onClick={() => onSelectStep(row.step)}
									style={{
										position: "absolute",
										top: 0,
										left: 0,
										width: "100%",
										height: `${vRow.size}px`,
										transform: `translateY(${vRow.start}px)`,
									}}
									className={`grid cursor-pointer grid-cols-[58px_86px_74px_220px_1fr] items-center border-b border-[#f2f3f6] px-3 font-mono-code text-[11.5px] ${
										isSelected
											? "bg-[#ebedf1] shadow-[inset_2px_0_0_#18181b]"
											: "hover:bg-[#f7f8fa]"
									}`}
								>
									<span className="text-[11px] text-[#9ca2ae]">#{row.step}</span>
									<span
										className={`text-[11px] ${
											isFuncRet ? "text-[#6d28d9]" : "text-[#737984]"
										}`}
									>
										{isFuncRet ? "CALLER" : `+0x${row.offset.toString(16)}`}
									</span>
									<span className="text-[11px] text-[#a8aeb9]">{hex32(row.insn)}</span>

									<div
										style={{
											paddingLeft:
												filterKind === "calls"
													? `${Math.min(row.depth, 6) * 12}px`
													: undefined,
										}}
										className="flex min-w-0 items-center gap-2 truncate pr-2"
									>
										<span
											className={`w-11 shrink-0 ${mnemonicTone(
												row.mnemonic,
												row.call_is_external,
											)}`}
										>
											{row.mnemonic}
										</span>
										<span className="truncate text-[#525866]">{row.operands}</span>
									</div>

									<div className="flex min-w-0 items-center gap-1.5 overflow-hidden text-[11px]">
										{labels.map((b) => (
											<span
												key={b.label}
												className={`shrink-0 rounded px-1.5 py-0.5 text-[10px] leading-none ${b.cls}`}
											>
												{b.label}
											</span>
										))}

										{row.call_target && (
											<span
												className={`shrink-0 ${
													row.call_is_external
														? "text-[#26604a]"
														: "text-[#1d4ed8]"
												}`}
											>
												-&gt; {row.call_target}
											</span>
										)}

										{row.svc && (
											<span className="shrink-0 text-[#c2254c]">
												svc#{row.svc.number} {row.svc.name}
												{row.svc.ret !== null ? ` = ${row.svc.ret}` : ""}
											</span>
										)}

										{row.mem.slice(0, 1).map((m, i) => (
											<button
												key={i}
												type="button"
												onClick={(e) => {
													e.stopPropagation();
													onSelectStep(row.step);
													onInspectMemory(m.addr, 0);
												}}
												className="shrink-0 rounded bg-[#f1f2f5] px-1.5 text-[10.5px] text-[#3f434a] transition hover:bg-[#e5e7ec] hover:text-[#111214]"
											>
												[{hexCompact(m.addr)}]{" "}
												<span
													className={
														m.is_write ? "text-[#b45309]" : "text-[#737984]"
													}
												>
													{m.is_write ? "<=" : "=>"}
												</span>{" "}
												{hexCompact(m.value)}
											</button>
										))}

										{row.deltas.slice(0, 2).map((d) => (
											<span key={d.index} className="truncate text-[#737984]">
												<span className="text-[#2c3038]">{d.name}</span>=
												{hexCompact(d.after)}
											</span>
										))}
									</div>
								</div>
							);
						})}
					</div>
				)}
			</div>
		</section>
	);
}
