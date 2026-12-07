import { X } from "lucide-react";
import { formatBytes, hex64 } from "../lib/format";
import { TraceSessionInfo } from "../lib/types";

interface MetaModalProps {
	session: TraceSessionInfo;
	onClose: () => void;
}

export function MetaModal({ session, onClose }: MetaModalProps) {
	return (
		<div
			onClick={onClose}
			className="fixed inset-0 z-50 flex items-center justify-center bg-black/25 p-4"
		>
			<div
				onClick={(e) => e.stopPropagation()}
				className="w-full max-w-lg rounded-md border border-[#cfd6e2] bg-white shadow-lg"
			>
				<div className="flex items-center justify-between border-b border-[#e5e9f0] px-4 py-2.5">
					<span className="text-xs font-semibold text-[#111827]">
						.ktr Header Metadata
					</span>
					<button
						type="button"
						onClick={onClose}
						className="rounded p-0.5 text-[#6b7280] hover:bg-[#f1f4f8] hover:text-[#111827]"
					>
						<X className="h-4 w-4" />
					</button>
				</div>

				<div className="space-y-3 p-4 font-mono-code text-xs">
					<div className="grid grid-cols-[110px_1fr] gap-y-1.5">
						<span className="text-[#737984]">path</span>
						<span className="truncate text-[#111214]">{session.path}</span>
						<span className="text-[#737984]">magic / ver</span>
						<span className="text-[#111214]">KTRF (0x4652544b) / v{session.version}</span>
						<span className="text-[#737984]">target_pid</span>
						<span className="text-[#111214]">{session.target_pid}</span>
						<span className="text-[#737984]">module_name</span>
						<span className="font-medium text-[#111214]">{session.module_name}</span>
						<span className="text-[#737984]">module_base</span>
						<span className="text-[#3f434a]">{hex64(session.module_base)}</span>
						<span className="text-[#737984]">entry_pc</span>
						<span className="font-medium text-[#111214]">{hex64(session.entry_pc)}</span>
						<span className="text-[#737984]">file_size</span>
						<span className="text-[#3f434a]">{formatBytes(session.file_bytes)}</span>
					</div>

					<div className="border-t border-[#e5e9f0] pt-2.5">
						<div className="mb-1.5 text-[10px] font-semibold uppercase tracking-wider text-[#6b7280]">
							Executable Ranges ({session.ranges.length})
						</div>
						<div className="space-y-1">
							{session.ranges.map((r, i) => (
								<div
									key={i}
									className="flex justify-between rounded bg-[#f5f6f8] px-2 py-1 text-[11px] text-[#374151]"
								>
									<span>
										[{i}] {hex64(r.start)} - {hex64(r.end)}
									</span>
									<span className="text-[#6b7280]">
										{formatBytes(r.end - r.start)}
									</span>
								</div>
							))}
						</div>
					</div>
				</div>
			</div>
		</div>
	);
}
