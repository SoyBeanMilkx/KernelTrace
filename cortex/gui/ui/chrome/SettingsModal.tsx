import { Settings } from "lucide-react";
import { FitButton } from "./FitText";
import { DialogHeader, SurfaceDialog } from "./SurfaceDialog";
import { ThemeControl } from "./ThemeControl";
import type { CortexSettings } from "../state/settings";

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
		<SurfaceDialog label="Settings" className="settings-dialog" onDismiss={onClose}>
			<DialogHeader title="Settings" icon={<Settings size={21} />} onClose={onClose} />
			<div className="settings-body">
				<ThemeControl settings={settings} onUpdate={onUpdate} />
				<div className="flex items-center justify-between">
					<span>Code font size</span>
					<div className="segments">
						{([11, 12, 13] as const).map((sz) => (
							<FitButton
								key={sz}
								type="button"
								onClick={() => onUpdate({ codeFontSize: sz })}
								aria-pressed={settings.codeFontSize === sz}
							>
								{`${sz}px`}
							</FitButton>
						))}
					</div>
				</div>

				<label className="flex cursor-pointer items-center justify-between">
					<span>Remember dock layout</span>
					<md-switch aria-label="Remember Dock Layout" selected={settings.rememberLayout}
						onInput={event => onUpdate({ rememberLayout: event.currentTarget.selected })} />
				</label>

				<div className="flex items-center justify-between">
					<span className="text-muted">Default workspace layout</span>
					<md-text-button
						onClick={() => {
							onResetLayout();
							onClose();
						}}
					>
						Reset layout
					</md-text-button>
				</div>
			</div>
		</SurfaceDialog>
	);
}
