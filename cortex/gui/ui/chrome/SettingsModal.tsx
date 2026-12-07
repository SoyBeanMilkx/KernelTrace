import { X } from "lucide-react";
import { CortexSettings } from "../state/settings";

interface SettingsModalProps {
	settings: CortexSettings;
	onUpdate: (patch: Partial<CortexSettings>) => void;
	onResetLayout: () => void;
	onClose: () => void;
}

export function SettingsModal({
	settings,
	onUpdate,
	onResetLayout,
	onClose,
}: SettingsModalProps) {
	return (
		<div
			onClick={onClose}
			className="fixed inset-0 z-50 flex items-center justify-center bg-black/25 p-4"
		>
			<div
				onClick={(e) => e.stopPropagation()}
				className="w-full max-w-md rounded-md border border-[#cfd6e2] bg-white shadow-lg"
			>
				<div className="flex items-center justify-between border-b border-[#e5e9f0] px-4 py-2.5">
					<span className="text-xs font-semibold text-[#111827]">Settings</span>
					<button
						type="button"
						onClick={onClose}
						className="rounded p-0.5 text-[#6b7280] hover:bg-[#f1f4f8] hover:text-[#111827]"
					>
						<X className="h-4 w-4" />
					</button>
				</div>

				<div className="space-y-4 p-4 text-xs text-[#374151]">
					<div className="flex items-center justify-between">
						<span>Code Font Size</span>
						<div className="flex rounded bg-[#eaecf0] p-0.5">
							{([11, 12, 13] as const).map((sz) => (
								<button
									key={sz}
									type="button"
									onClick={() => onUpdate({ codeFontSize: sz })}
									className={`rounded-xs px-2.5 py-0.5 font-mono-code text-[11px] ${
										settings.codeFontSize === sz
											? "bg-white text-[#111214] shadow-2xs"
											: "text-[#6b7280] hover:text-[#111214]"
									}`}
								>
									{sz}px
								</button>
							))}
						</div>
					</div>

					<label className="flex cursor-pointer items-center justify-between">
						<span>Remember Dock Layout</span>
						<input
							type="checkbox"
							checked={settings.rememberLayout}
							onChange={(e) => onUpdate({ rememberLayout: e.target.checked })}
							className="h-3.5 w-3.5 accent-[#18181b]"
						/>
					</label>

					<div className="flex items-center justify-between border-t border-[#e5e9f0] pt-3">
						<span className="text-[#6b7280]">Restore IDA-style default layout</span>
						<button
							type="button"
							onClick={() => {
								onResetLayout();
								onClose();
							}}
							className="rounded bg-[#eef0f3] px-2.5 py-1 text-[11px] text-[#1f2937] hover:bg-[#e2e5eb]"
						>
							Reset Layout
						</button>
					</div>
				</div>
			</div>
		</div>
	);
}
