import { useCallback, useEffect, useRef, useState } from "react";
import { MenuBar } from "./chrome/MenuBar";
import { MetaModal } from "./chrome/MetaModal";
import { SettingsModal } from "./chrome/SettingsModal";
import { INITIAL_OPEN_PANELS } from "./lib/layout";
import { PanelId } from "./lib/types";
import { useSettings } from "./state/settings";
import { TraceContext, useTraceStore } from "./state/trace";
import { Workbench, WorkbenchHandle } from "./workbench/Workbench";

export function App() {
	const store = useTraceStore();
	const { settings, updateSettings } = useSettings();
	const workbenchRef = useRef<WorkbenchHandle>(null);
	const [openPanels, setOpenPanels] = useState<Record<PanelId, boolean>>(INITIAL_OPEN_PANELS);

	useEffect(() => {
		store.registerMemoryReveal(() => {
			workbenchRef.current?.revealPanel("memory");
		});
		return () => store.registerMemoryReveal(null);
	}, [store.registerMemoryReveal]);

	const handleFocusSp = useCallback(() => {
		const sp = store.selectedRow?.regs[31];
		if (sp) {
			store.focusMemory(sp, 1, "cursor");
		}
	}, [store]);

	return (
		<TraceContext.Provider value={store}>
			<div className="flex h-screen w-screen flex-col overflow-hidden bg-[#f3f4f6] text-[#16181d]">
				<MenuBar
					session={store.workspace.session}
					openPanels={openPanels}
					onOpenFile={() => void store.handleOpenFile()}
					onLoadDemo={store.handleLoadDemo}
					onShowMeta={() => store.setShowMetaModal(true)}
					onSaveLayout={() => workbenchRef.current?.saveLayout()}
					onTogglePanel={(id) => workbenchRef.current?.togglePanel(id)}
					onFloatActive={() => workbenchRef.current?.floatActivePanel()}
					onResetLayout={() => workbenchRef.current?.resetLayout()}
					onJumpEntry={() => store.setSelectedStep(0)}
					onJumpEnd={() => {
						if (store.steps.length > 0) {
							store.setSelectedStep(store.steps[store.steps.length - 1].step);
						}
					}}
					onClearScope={() => store.selectCall(null, false)}
					onFocusSp={handleFocusSp}
					onShowSettings={() => store.setShowSettingsModal(true)}
				/>

				<Workbench
					ref={workbenchRef}
					rememberLayout={settings.rememberLayout}
					onPanelsChange={setOpenPanels}
					onNotify={(msg) => store.setStatusMessage(msg)}
				/>

				<footer className="flex h-6 shrink-0 items-center justify-between border-t border-[#dcdfe6] bg-[#f3f4f6] px-3 font-mono-code text-[11px] text-[#737984]">
					<span className="truncate">
						{store.statusMessage ?? store.workspace.session.path}
					</span>
					<span className="shrink-0">
						Drag Tab to Dock/Split · Click Float Icon to Detach · ↑/↓ Step
					</span>
				</footer>

				{store.showMetaModal && (
					<MetaModal
						session={store.workspace.session}
						onClose={() => store.setShowMetaModal(false)}
					/>
				)}

				{store.showSettingsModal && (
					<SettingsModal
						settings={settings}
						onUpdate={updateSettings}
						onResetLayout={() => workbenchRef.current?.resetLayout()}
						onClose={() => store.setShowSettingsModal(false)}
					/>
				)}
			</div>
		</TraceContext.Provider>
	);
}
