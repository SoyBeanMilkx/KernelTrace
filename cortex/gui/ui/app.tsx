import { useCallback, useEffect, useRef, useState } from "react";
import { ReferenceWorkspace } from "./references/ReferenceWorkspace";
import { FolderOpen } from "lucide-react";
import { LoadError, LoadProgress } from "./chrome/LoadProgress";
import { MenuBar } from "./chrome/MenuBar";
import { MetaModal } from "./chrome/MetaModal";
import { SettingsModal } from "./chrome/SettingsModal";
import { SurfacePresence } from "./chrome/SurfacePresence";
import { clearStoredLayout, INITIAL_OPEN_PANELS } from "./lib/layout";
import { PanelId } from "./lib/types";
import { useSettings } from "./state/settings";
import { PanelContexts } from "./state/panelContexts";
import { useTraceStore } from "./state/trace";
import { Workbench, WorkbenchHandle } from "./workbench/Workbench";

export function App() {
	const store = useTraceStore();
	const { workspace } = store;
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
		const sp = store.instruction.currentRow?.regs[31];
		if (sp && BigInt(sp) !== 0n) {
			store.session?.focusMemory(BigInt(sp), 1, "cursor");
		}
	}, [store]);

	return (
		<div className="flex h-screen w-screen flex-col overflow-hidden bg-workspace text-ink">
			<MenuBar
				session={workspace?.session}
				openPanels={openPanels}
				onOpenFile={() => void store.handleOpenFile()}
				onLoadDemo={store.handleLoadDemo}
				canSaveAnalysis={store.canSaveAnalysis}
				onSaveAnalysis={() => void store.handleSaveAnalysis()}
				onShowMeta={() => store.setShowMetaModal(true)}
				onSaveLayout={() => workbenchRef.current?.saveLayout()}
				onTogglePanel={(id) => workbenchRef.current?.togglePanel(id)}
				onFloatActive={() => workbenchRef.current?.floatActivePanel()}
				onResetLayout={() => workbenchRef.current?.resetLayout()}
				onJumpEntry={() => store.traceView.jumpToStep(0)}
				onJumpEnd={() => store.traceView.jumpToStep(store.traceView.stepCount - 1)}
				onClearScope={() => store.calls.selectCall(null)}
				onFocusSp={handleFocusSp}
				onShowSettings={() => store.setShowSettingsModal(true)}
			/>

			{workspace ? <ReferenceWorkspace key={workspace.file?.id ?? "demo"} store={store} reveal={id => workbenchRef.current?.revealPanel(id)}><PanelContexts state={store}><Workbench
				ref={workbenchRef}
				ready={store.workspaceReady}
				rememberLayout={settings.rememberLayout}
				onPanelsChange={setOpenPanels}
				onNotify={store.setStatusMessage}
			/></PanelContexts></ReferenceWorkspace> : <main aria-labelledby="open-trace-heading" className="grid min-h-0 flex-1 place-items-center overflow-auto bg-panel p-6">
				<div className="welcome-content flex flex-col items-center text-center">
					<h1 id="open-trace-heading" className="text-[26px] leading-9 font-medium text-ink">打开跟踪文件</h1>
					<p className="mt-2 text-sm leading-6 text-muted">支持 .ktr 跟踪记录和 .atr 分析文件</p>
					<md-filled-button className="welcome-open mt-6" onClick={() => void store.handleOpenFile()}>
						<FolderOpen slot="icon" aria-hidden="true" />选择文件
					</md-filled-button>
				</div>
			</main>}

			{(workspace || store.statusMessage) && <footer className="status-line flex h-6 shrink-0 items-center justify-between gap-3 px-4 text-[11px] text-muted">
				<span className="truncate font-mono-code">
					{store.statusMessage ?? workspace?.session.path}
				</span>
				{workspace && <span className="shrink-0">
					Drag tabs to dock · ↑ ↓ Step
				</span>}
			</footer>}

			<SurfacePresence>
				{store.loadError ? <LoadError {...store.loadError} close={store.dismissLoadError}
					openFile={() => void store.handleOpenFile()} changeDirectory={() => void store.handleOpenFile(true)} />
					: store.loadProgress && <LoadProgress {...store.loadProgress} name={workspace?.session.path.split(/[\\/]/).pop() ?? ""} cancel={store.cancelLoad} />}
			</SurfacePresence>

			<SurfacePresence>{workspace && store.showMetaModal && (
				<MetaModal
					session={workspace.session}
					onClose={() => store.setShowMetaModal(false)}
				/>
			)}</SurfacePresence>

			<SurfacePresence>{store.showSettingsModal && (
				<SettingsModal
					settings={settings}
					onUpdate={updateSettings}
					onResetLayout={() => {
						if (workbenchRef.current) workbenchRef.current.resetLayout();
						else clearStoredLayout();
					}}
					onClose={() => store.setShowSettingsModal(false)}
				/>
			)}</SurfacePresence>
		</div>
	);
}
