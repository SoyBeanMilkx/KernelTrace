import { Check } from "lucide-react";
import { useState } from "react";
import { decodePstateFlags, hex64, hexCompact, rawHex12 } from "../lib/format";
import { REG_NAMES, TraceStep } from "../lib/types";

interface RegisterPanelProps {
	row: TraceStep | null;
	onInspectMemory: (addr: number, size?: number) => void;
}

function isInspectableAddr(index: number, val: number): boolean {
	return index !== 32 && val >= 0x1000;
}

export function RegisterPanel({ row, onInspectMemory }: RegisterPanelProps) {
	const [copiedReg, setCopiedReg] = useState<number | null>(null);

	function copyValue(index: number, val: number) {
		void navigator.clipboard?.writeText(hex64(val));
		setCopiedReg(index);
		window.setTimeout(() => setCopiedReg(null), 900);
	}

	if (!row) {
		return (
			<aside className="flex h-full w-full flex-col bg-[#f8f9fa] p-4 text-xs text-[#8b919d]">
				选择一条指令查看寄存器
			</aside>
		);
	}

	const changedSet = new Set(row.deltas.map((d) => d.index));
	const pstate = row.regs[32] ?? 0;

	return (
		<aside
			style={{ fontSize: "var(--cortex-code-size)" }}
			className="flex h-full w-full flex-col bg-[#f8f9fa]"
		>
			<div className="border-b border-[#e2e4e9] bg-white px-3 py-2">
				<div className="flex items-center justify-between text-[11px] text-[#737984]">
					<span className="font-semibold text-[#111214]">Step #{row.step}</span>
					<span className="font-mono-code">
						CPU {row.cpu} · {decodePstateFlags(pstate)}
					</span>
				</div>
				<div className="mt-0.5 font-mono-code text-xs text-[#111214]">
					<span>{row.mnemonic}</span>{" "}
					<span className="text-[#525866]">{row.operands}</span>
				</div>
				<div className="mt-0.5 flex justify-between font-mono-code text-[10.5px] text-[#8b919d]">
					<span>{hex64(row.pc)}</span>
					<span>ts {row.timestamp}</span>
				</div>
			</div>

			{(row.deltas.length > 0 || row.mem.length > 0 || row.svc !== null) && (
				<div className="space-y-1.5 border-b border-[#e2e4e9] bg-[#fafafa] px-2.5 py-2 text-[11px]">
					{row.deltas.length > 0 && (
						<div className="space-y-0.5 font-mono-code">
							{row.deltas.map((d) => (
								<div key={d.index} className="flex items-center justify-between">
									<span className="text-[#1d4ed8]">{d.name}</span>
									<span className="truncate pl-2 text-[#8b919d]">
										{hexCompact(d.before)} -&gt;{" "}
										<span className="text-[#111214]">{hexCompact(d.after)}</span>
									</span>
								</div>
							))}
						</div>
					)}

					{row.mem.length > 0 && (
						<div className="space-y-0.5 font-mono-code">
							{row.mem.map((m, i) => (
								<button
									key={i}
									type="button"
									onClick={() => onInspectMemory(m.addr, 0)}
									className="flex w-full items-center justify-between rounded bg-[#f1f2f5] px-2 py-1 text-left transition hover:bg-[#e6e8ed]"
								>
									<span className="text-[#525866]">
										<span className={m.is_write ? "text-[#b45309]" : "text-[#3f434a]"}>
											{m.is_write ? "W" : "R"}
											{m.size}
										</span>{" "}
										{hexCompact(m.addr)}
									</span>
									<span className="text-[#111214]">{hexCompact(m.value)}</span>
								</button>
							))}
						</div>
					)}

					{row.svc && (
						<div className="rounded bg-[#fdf2f4] px-2 py-1 font-mono-code text-[#c2254c]">
							<div className="flex justify-between">
								<span>
									svc#{row.svc.number} {row.svc.name}
								</span>
								<span>ret={row.svc.ret !== null ? row.svc.ret : "?"}</span>
							</div>
							<div className="mt-0.5 truncate text-[10px] text-[#9f1239]">
								{row.svc.args.slice(0, 4).map(hexCompact).join(", ")}
							</div>
						</div>
					)}
				</div>
			)}

			<div className="flex items-center justify-between border-b border-[#e5e7ec] px-2.5 py-1 text-[10px] font-semibold uppercase tracking-wider text-[#737984]">
				<span>Registers (33)</span>
				<span>Click Mem · R-Click Copy</span>
			</div>

			<div className="flex-1 overflow-y-auto bg-white p-1.5 font-mono-code text-[10.5px]">
				<div className="grid grid-cols-2 gap-x-2 gap-y-0.5">
					{REG_NAMES.map((name, idx) => {
						const val = row.regs[idx] ?? 0;
						const changed = changedSet.has(idx);
						const copied = copiedReg === idx;
						const canInspect = isInspectableAddr(idx, val);

						return (
							<button
								key={name}
								type="button"
								onClick={() => {
									if (canInspect) {
										onInspectMemory(val, 1);
									} else {
										copyValue(idx, val);
									}
								}}
								onDoubleClick={() => copyValue(idx, val)}
								onContextMenu={(e) => {
									e.preventDefault();
									copyValue(idx, val);
								}}
								title={
									canInspect
										? `${name} = ${hex64(val)} (Click: Memory · Right-click: Copy)`
										: `${name} = ${hex64(val)} (Click: Copy)`
								}
								className={`flex min-w-0 cursor-pointer items-center justify-between rounded-xs px-1.5 py-0.5 text-left transition ${
									changed
										? "bg-[#f0f4ff] text-[#1d4ed8] hover:bg-[#e5edff]"
										: "text-[#2c3038] hover:bg-[#eff0f3]"
								}`}
							>
								<span
									className={`w-8 shrink-0 ${
										changed ? "text-[#1d4ed8]" : "text-[#8b919d]"
									}`}
								>
									{copied ? <Check className="inline h-3 w-3 text-[#26604a]" /> : name}
								</span>

								<span className="min-w-0 flex-1 truncate text-right">
									{rawHex12(val)}
								</span>
							</button>
						);
					})}
				</div>
			</div>
		</aside>
	);
}
