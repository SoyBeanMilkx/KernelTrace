import { ContextMenus } from "./chrome/ContextMenu";
import { useCallNavigation } from "./analysis/useCallNavigation";
import { useCallback, useEffect, useRef, useState } from "react";
import { TraceDiff } from "./diff/TraceDiff";
import { OpenSlice, SliceDialog } from "./taint/SliceDialog";
import type { Start } from "./taint/useTaintScan";
import { ReferenceWorkspace } from "./references/ReferenceWorkspace";
import { FolderOpen } from "lucide-react";
import { LoadError, LoadProgress } from "./chrome/LoadProgress";
import { MenuBar } from "./chrome/MenuBar";
import { MetaModal } from "./chrome/MetaModal";
import { SettingsModal } from "./chrome/SettingsModal";
import { clearStoredLayout, INITIAL_OPEN_PANELS } from "./lib/layout";
import { PanelId } from "./lib/types";
import { useSettings } from "./state/settings";
import { PanelContexts } from "./state/panelContexts";
import { useTraceStore } from "./state/trace";
import { Workbench, WorkbenchHandle } from "./workbench/Workbench";

export function App() {
	const store = useTraceStore();
	const { workspace } = store;
	const callStep = useCallNavigation(store);
	const { settings, updateSettings } = useSettings();
	const workbenchRef = useRef<WorkbenchHandle>(null);
	const [openPanels, setOpenPanels] = useState<Record<PanelId, boolean>>(INITIAL_OPEN_PANELS);

	useEffect(() => {
		store.registerMemoryReveal(() => {
			workbenchRef.current?.revealPanel("memory");
		});
		return () => store.registerMemoryReveal(null);
	}, [store.registerMemoryReveal]);

	const [slice, setSlice] = useState<{ id: number; start: Start } | null>(null);
	const file = workspace?.file;
	const openSlice = file && store.workspaceReady ? (start: Start) => setSlice({ id: file.id, start }) : null;
	const row = store.instruction.currentRow;
	const [diff, setDiff] = useState<{ base: number; visible: boolean } | null>(null);
	const [reveal, setReveal] = useState<{ id: number; tid: number; step: number } | null>(null);
	const primary = store.primary;
	const comparing = !!primary?.file && diff?.base === primary.file.id;
	const openDiff = () => { if (primary?.file) setDiff({ base: primary.file.id, visible: true }); };
	useEffect(() => {
		if (reveal && file?.id === reveal.id && row?.tid === reveal.tid && row.step === reveal.step) {
			workbenchRef.current?.revealPanel("trace");
			setReveal(null);
		}
	}, [reveal, file, row]);
	const handleFocusSp = useCallback(() => {
		const sp = store.instruction.currentRow?.regs[31];
		if (sp && BigInt(sp) !== 0n) {
			store.session?.focusMemory(BigInt(sp), 1, "cursor");
		}
	}, [store]);

	return (
		<OpenSlice.Provider value={openSlice}><div className="flex h-screen w-screen flex-col overflow-hidden bg-workspace text-ink">
			<ContextMenus key={workspace?.file?.id ?? "demo"}><ReferenceWorkspace store={store} reveal={id => workbenchRef.current?.revealPanel(id)}>
			<MenuBar
				onCallStep={callStep ? mode => { void callStep(mode); workbenchRef.current?.revealPanel("trace"); } : undefined}
				session={workspace?.session}
				openPanels={openPanels}
				onOpenFile={() => void store.handleOpenFile()}
				onLoadDemo={store.handleLoadDemo}
				canSaveAnalysis={store.canSaveAnalysis}
				canCompare={!!file && store.workspaceReady}
				onCompare={openDiff}
				canExportSlice={!!openSlice && !!row}
				onExportSlice={() => {
					if (row) openSlice?.({ tid: row.tid, step: row.step, forward: false, after: true,
						seed: { kind: "register", register: row.deltas[0]?.index ?? 0, width: 8 } });
				}}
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

			{workspace ? <PanelContexts state={store}><Workbench
				ref={workbenchRef}
				ready={store.workspaceReady}
				rememberLayout={settings.rememberLayout}
				onPanelsChange={setOpenPanels}
				onNotify={store.setStatusMessage}
			/></PanelContexts> : <main aria-labelledby="open-trace-heading" className="grid min-h-0 flex-1 place-items-center overflow-auto bg-panel p-6">
				<div className="welcome-content flex flex-col items-center text-center">
					<h1 id="open-trace-heading" className="text-[26px] leading-9 font-medium text-ink">打开跟踪文件</h1>
					<p className="mt-2 text-sm leading-6 text-muted">支持 .ktr 跟踪记录和 .atr 分析文件</p>
					<md-filled-button className="welcome-open mt-6" onClick={() => void store.handleOpenFile()}>
						<FolderOpen slot="icon" aria-hidden="true" />选择文件
					</md-filled-button>
				</div>
			</main>}
			</ReferenceWorkspace></ContextMenus>

			{(workspace || store.statusMessage) && <footer className="status-line flex h-6 shrink-0 items-center justify-between gap-3 px-4 text-[11px] text-muted">
				<span className="truncate font-mono-code">
					{store.statusMessage ?? workspace?.session.path}
				</span>
				{comparing && !diff.visible && <button className="text-action ml-auto shrink-0" onClick={openDiff}>Back to Trace Diff</button>}
				{workspace && <span className="shrink-0">
					Drag tabs to dock · ↑ ↓ Step
				</span>}
			</footer>}

			{store.loadError ? <LoadError {...store.loadError} close={store.dismissLoadError}
				openFile={() => void store.handleOpenFile()} changeDirectory={() => void store.handleOpenFile(true)} />
				: store.loadProgress && <LoadProgress {...store.loadProgress} name={workspace?.session.path.split(/[\\/]/).pop() ?? ""} cancel={store.cancelLoad} />}

			{workspace && store.showMetaModal && (
				<MetaModal
					session={workspace.session}
					onClose={() => store.setShowMetaModal(false)}
				/>
			)}

			{store.showSettingsModal && (
				<SettingsModal
					settings={settings}
					onUpdate={updateSettings}
					onResetLayout={() => {
						if (workbenchRef.current) workbenchRef.current.resetLayout();
						else clearStoredLayout();
					}}
					onClose={() => store.setShowSettingsModal(false)}
				/>
			)}
			{comparing && <TraceDiff key={diff.base} base={primary} initialTid={store.calls.activeTid} visible={diff.visible}
				onHide={() => setDiff({ ...diff, visible: false })} onEnd={() => { store.selectDiffFile(primary); setDiff(null); }}
				onReplace={() => store.selectDiffFile(primary)}
				onJump={(loaded,tid,step) => {
					store.selectDiffFile(loaded);
					store.visitReference(tid, step);
					setReveal({ id: loaded.file!.id, tid, step });
					setDiff({ ...diff, visible: false });
				}}/>}
			{slice && file && slice.id === file.id && <SliceDialog id={file.id} start={slice.start}
				steps={workspace.session.threads.find(t => t.tid === slice.start.tid)?.step_count ?? 0}
				onSaved={store.setStatusMessage} onClose={() => setSlice(null)}/>}
		</div></OpenSlice.Provider>
	);
}
