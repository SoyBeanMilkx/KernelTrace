import { ChevronDown, ChevronRight } from "lucide-react";
import { useState } from "react";
import { hexCompact } from "../lib/format";
import { CallNode, ThreadSummary } from "../lib/types";

interface CallTreePanelProps {
	threads: ThreadSummary[];
	activeTid: number | null;
	nodes: CallNode[];
	selectedCallId: number | null;
	selectedCall: CallNode | null;
	onSelectTid: (tid: number) => void;
	onSelectCall: (callId: number | null, jumpToStep?: boolean) => void;
	onJumpStep: (step: number) => void;
}

export function CallTreePanel({
	threads,
	activeTid,
	nodes,
	selectedCallId,
	selectedCall,
	onSelectTid,
	onSelectCall,
	onJumpStep,
}: CallTreePanelProps) {
	const [collapsed, setCollapsed] = useState<Record<number, boolean>>({});

	const childrenMap = new Map<number | null, CallNode[]>();
	for (const node of nodes) {
		const list = childrenMap.get(node.parent_id) ?? [];
		list.push(node);
		childrenMap.set(node.parent_id, list);
	}

	function toggleCollapse(id: number) {
		setCollapsed((prev) => ({ ...prev, [id]: !prev[id] }));
	}

	function renderBranch(parentId: number | null) {
		const list = childrenMap.get(parentId) ?? [];
		return list.map((node) => {
			const children = childrenMap.get(node.id) ?? [];
			const isCollapsed = Boolean(collapsed[node.id]);
			const isSelected = selectedCallId === node.id;

			return (
				<div key={node.id}>
					<div
						onClick={() => onSelectCall(node.id, true)}
						style={{ paddingLeft: `${6 + node.depth * 14}px` }}
						className={`flex cursor-pointer items-center gap-1 rounded-xs py-1 pr-2 text-xs ${
							isSelected
								? "bg-[#e5e7ec] font-medium text-[#111214]"
								: "text-[#2c3038] hover:bg-[#eff0f3]"
						}`}
					>
						{children.length > 0 ? (
							<button
								type="button"
								onClick={(e) => {
									e.stopPropagation();
									toggleCollapse(node.id);
								}}
								className="flex h-4 w-4 shrink-0 items-center justify-center text-[#737984] hover:text-[#111214]"
							>
								{isCollapsed ? (
									<ChevronRight className="h-3 w-3" />
								) : (
									<ChevronDown className="h-3 w-3" />
								)}
							</button>
						) : (
							<span className="h-4 w-4 shrink-0" />
						)}

						<span
							className={`min-w-0 flex-1 truncate font-mono-code text-[11.5px] ${
								node.is_external ? "text-[#26604a]" : ""
							}`}
							title={`${node.module}!${node.name}`}
						>
							{node.is_external ? `${node.module}!${node.name}` : node.name}
						</span>

						<span className="shrink-0 font-mono-code text-[10px] text-[#8b919d]">
							{node.is_external ? "ext" : node.total_steps}
						</span>
					</div>

					{!isCollapsed && children.length > 0 && renderBranch(node.id)}
				</div>
			);
		});
	}

	return (
		<aside className="flex h-full w-full flex-col bg-[#f8f9fa]">
			<div className="border-b border-[#e2e4e9] p-2">
				<div className="mb-1 text-[10px] font-semibold uppercase tracking-wider text-[#737984]">
					Thread
				</div>
				<div className="inline-flex flex-wrap gap-0.5 rounded bg-[#eaecf0] p-0.5">
					{threads.map((t) => {
						const active = t.tid === activeTid;
						return (
							<button
								key={t.tid}
								type="button"
								onClick={() => onSelectTid(t.tid)}
								className={`rounded-xs px-2 py-0.5 font-mono-code text-[11px] transition ${
									active
										? "bg-white text-[#111214] shadow-2xs"
										: "text-[#6b707a] hover:text-[#111214]"
								}`}
							>
								{t.tid} ({t.step_count})
							</button>
						);
					})}
					{threads.length === 0 && (
						<span className="px-1.5 text-[11px] text-[#8b919d]">无线程数据</span>
					)}
				</div>
			</div>

			<div className="flex items-center justify-between border-b border-[#e2e4e9] px-2.5 py-1.5">
				<span className="text-[10px] font-semibold uppercase tracking-wider text-[#737984]">
					Calls ({nodes.length})
				</span>
				{selectedCallId !== null && (
					<button
						type="button"
						onClick={() => onSelectCall(null, false)}
						className="text-[11px] text-[#3f434a] underline hover:text-[#111214]"
					>
						Clear
					</button>
				)}
			</div>

			<div className="flex-1 overflow-y-auto p-1">
				{nodes.length > 0 ? (
					renderBranch(null)
				) : (
					<div className="px-2 py-6 text-center text-xs text-[#8b919d]">
						暂无调用树
					</div>
				)}
			</div>

			{selectedCall && (
				<div className="border-t border-[#e2e4e9] bg-white p-2.5 text-[11px]">
					<div className="mb-1 truncate font-mono-code font-semibold text-[#111214]">
						{selectedCall.name}
					</div>
					<div className="space-y-0.5 font-mono-code text-[#3f434a]">
						<div className="flex justify-between">
							<span className="text-[#737984]">module</span>
							<span>{selectedCall.module}</span>
						</div>
						<div className="flex justify-between">
							<span className="text-[#737984]">steps</span>
							<span>
								#{selectedCall.start_step}..#{selectedCall.end_step}
							</span>
						</div>
						<div className="flex justify-between">
							<span className="text-[#737984]">ret x0</span>
							<span className="font-medium text-[#111214]">
								{selectedCall.ret_val !== null ? hexCompact(selectedCall.ret_val) : "-"}
							</span>
						</div>
					</div>
					<div className="mt-2 flex gap-1.5">
						<button
							type="button"
							onClick={() => onJumpStep(selectedCall.start_step)}
							className="flex-1 rounded bg-[#eef0f3] py-1 text-[11px] text-[#1f2329] hover:bg-[#e2e5eb]"
						>
							Entry
						</button>
						<button
							type="button"
							onClick={() => onJumpStep(selectedCall.end_step)}
							className="flex-1 rounded bg-[#eef0f3] py-1 text-[11px] text-[#1f2329] hover:bg-[#e2e5eb]"
						>
							Return
						</button>
					</div>
				</div>
			)}
		</aside>
	);
}
