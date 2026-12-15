import { ActivityBar } from "./chrome/Progress";
import { ReportsWorkspace } from "./reports/Workspace";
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
import { SaveAnalysisDialog } from "./chrome/SaveAnalysisDialog";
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
			<ActivityBar/>
			<ContextMenus key={file?.id}><ReportsWorkspace store={store} reveal={id => workbenchRef.current?.revealPanel(id)}><ReferenceWorkspace store={store} reveal={id => workbenchRef.current?.revealPanel(id)}>
			<MenuBar
				onCallStep={callStep ? mode => { void callStep(mode); workbenchRef.current?.revealPanel("trace"); } : undefined}
				session={workspace?.session}
				openPanels={openPanels}
				onOpenFile={() => void store.handleOpenFile()}
				onOpenWithSymbols={() => void store.handleOpenFile(false, true)}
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
				onJumpEntry={() => store.traceView.jumpToStep(store.calls.invocation?.first ?? 0)}
				onJumpEnd={() => store.traceView.jumpToStep(store.calls.invocation?.last ?? store.traceView.stepCount - 1)}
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
			/></PanelContexts> : <main aria-labelledby="open-trace-heading" className="welcome-panel grid min-h-0 flex-1 place-items-center overflow-auto bg-panel p-6">
				<div className="welcome-content flex flex-col items-center text-center">
					<svg className="welcome-mark" aria-hidden="true" viewBox="0 0 72 72" fill="none" stroke="currentColor" strokeWidth="3.5" strokeLinecap="round">
						<path pathLength="1" d="M19 36h7c12 0 8-16 20-16h6M26 36c12 0 8 16 20 16h6M26 36h21" />
						<circle cx="17" cy="36" r="4" /><circle cx="53" cy="20" r="4" />
						<circle cx="49" cy="36" r="4" /><circle cx="53" cy="52" r="4" />
					</svg>
					<h1 id="open-trace-heading" className="text-[32px] leading-10 font-semibold tracking-tight text-ink">Cortex</h1>
					<p className="mt-2 text-sm leading-6 text-muted">打开 .ktr 跟踪记录或 .atr 分析文件</p>
					<md-filled-button className="welcome-open mt-6" onClick={() => void store.handleOpenFile()}>
						<FolderOpen slot="icon" aria-hidden="true" />打开文件
					</md-filled-button>
					<kbd className="mt-3 font-mono-code text-ui text-muted">{navigator.platform.startsWith("Mac") ? "⌘ O" : "Ctrl + O"}</kbd>
				</div>
			</main>}
			</ReferenceWorkspace></ReportsWorkspace></ContextMenus>

			{(workspace || store.statusMessage) && <footer className="status-line flex h-6 shrink-0 items-center justify-between gap-3 px-4 text-caption text-muted">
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
				: store.loadProgress && <LoadProgress {...store.loadProgress} cancel={store.cancelLoad} />}

			{workspace && store.showMetaModal && (
				<MetaModal archiveVersion={file?.archiveVersion}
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
			<SaveAnalysisDialog {...store.archiveDialog} />
		</div></OpenSlice.Provider>
	);
}
