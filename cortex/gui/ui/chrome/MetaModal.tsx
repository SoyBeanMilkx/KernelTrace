import { DialogHeader, SurfaceDialog } from "./SurfaceDialog";
import { formatBytes, hex64 } from "../lib/format";
import { TraceSessionInfo } from "../lib/types";

interface MetaModalProps {
	session: TraceSessionInfo;
	onClose: () => void;
}

export function MetaModal({ session, onClose }: MetaModalProps) {
	return (
		<SurfaceDialog label="Trace metadata" className="metadata-dialog" onDismiss={onClose}>
			<DialogHeader title="Trace metadata" onClose={onClose} />
			<div className="space-y-3 p-5 font-mono-code text-xs">
				<div className="grid grid-cols-[110px_1fr] gap-y-1.5">
					<span className="text-muted">path</span>
					<span className="break-all text-ink">{session.path}</span>
					<span className="text-muted">magic / ver</span>
					<span className="text-ink">KTRF (0x4652544b) / v{session.version}</span>
					<span className="text-muted">target_pid</span>
					<span className="text-ink">{session.target_pid}</span>
					<span className="text-muted">module_name</span>
					<span className="font-medium text-ink">{session.module_name}</span>
					<span className="text-muted">module_base</span>
					<span className="text-body">{hex64(session.module_base)}</span>
					<span className="text-muted">entry_pc</span>
					<span className="font-medium text-ink">{hex64(session.entry_pc)}</span>
					<span className="text-muted">file_size</span>
					<span className="text-body">{formatBytes(session.file_bytes)}</span>
				</div>

				<div className="border-t border-rule pt-2.5">
					<div className="mb-1.5 text-[10px] font-semibold uppercase tracking-wider text-muted">
						Executable Ranges ({session.ranges.length})
					</div>
					<div className="space-y-1">
						{session.ranges.map((r, i) => (
							<div
								key={i}
								className="flex justify-between rounded bg-subtle px-2 py-1 text-[11px] text-body"
							>
								<span>
									[{i}] {hex64(r.start)} - {hex64(r.end)}
								</span>
								<span className="text-muted">
									{formatBytes(Number(BigInt(r.end) - BigInt(r.start)))}
								</span>
							</div>
						))}
					</div>
				</div>
			</div>
		</SurfaceDialog>
	);
}
