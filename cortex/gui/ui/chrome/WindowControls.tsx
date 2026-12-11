import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";

export function WindowControls() {
	const [maximized, setMaximized] = useState(false);

	useEffect(() => {
		const win = getCurrentWindow();
		let active = true;
		let unlisten: (() => void) | undefined;

		const syncState = () => {
			void win.isMaximized().then((value) => {
				if (active) setMaximized(value);
			}).catch(() => {});
		};

		syncState();
		void win.onResized(syncState).then((fn) => {
			if (active) unlisten = fn;
			else fn();
		}).catch(() => {});

		return () => {
			active = false;
			unlisten?.();
		};
	}, []);

	const win = getCurrentWindow();

	return (
		<div className="window-controls flex h-full shrink-0 items-stretch select-none">
			<button
				type="button"
				className="window-control"
				aria-label="Minimize"
				title="Minimize"
				onClick={() => void win.minimize()}
			>
				<svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
					<path d="M0 5h10" stroke="currentColor" strokeWidth="1" fill="none" />
				</svg>
			</button>

			<button
				type="button"
				className="window-control"
				aria-label={maximized ? "Restore" : "Maximize"}
				title={maximized ? "Restore" : "Maximize"}
				onClick={() => void win.toggleMaximize()}
			>
				{maximized ? (
					<svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
						<path d="M2.5 2.5V0.5h7v7h-2" stroke="currentColor" strokeWidth="1" fill="none" />
						<rect x="0.5" y="2.5" width="7" height="7" stroke="currentColor" strokeWidth="1" fill="none" />
					</svg>
				) : (
					<svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
						<rect x="0.5" y="0.5" width="9" height="9" stroke="currentColor" strokeWidth="1" fill="none" />
					</svg>
				)}
			</button>

			<button
				type="button"
				className="window-control window-control-close"
				aria-label="Close"
				title="Close"
				onClick={() => void win.close()}
			>
				<svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
					<path d="M0.5 0.5L9.5 9.5M9.5 0.5L0.5 9.5" stroke="currentColor" strokeWidth="1.05" fill="none" />
				</svg>
			</button>
		</div>
	);
}
