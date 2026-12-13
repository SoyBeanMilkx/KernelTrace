import {
	DockviewApi,
	DockviewReact,
	DockviewDefaultTab,
	type IDockviewPanelHeaderProps,
	DockviewReadyEvent,
	IDockviewHeaderActionsProps,
	IDockviewPanelProps,
	themeLight,
} from "dockview-react";

import { Activity, ChartNoAxesColumn, Columns2, History, ListChecks, Binary, Workflow, Braces, CaseSensitive, Cpu, GitFork, ListTree, PictureInPicture2 } from "lucide-react";
import { lazy, Suspense, memo, useCallback, useEffect, useImperativeHandle, useRef, useSyncExternalStore } from "react";
import {
	addPanelAtDefaultSlot,
	applyDefaultLayout,
	clearStoredLayout,
	readOpenPanels,
	restoreStoredLayout,
	saveStoredLayout,
} from "../lib/layout";
import { PanelId } from "../lib/types";
import { ControlFlowWorkspace } from "../controlFlow/workspace";
import { ControlFlowPanel } from "../controlFlow/ControlFlowPanel";
import { CallGraphPanel } from "../panels/CallGraphPanel";
import { CallTreePanel } from "../panels/CallTreePanel";
import { RegisterPanel } from "../panels/RegisterPanel";
import { StringsPanel } from "../panels/StringsPanel";
import { TracePanel } from "../panels/TracePanel";
import { useMemorySnapshot } from "../panels/memory/useMemorySnapshot";
import { MemoryPanel } from "../panels/memory/MemoryPanel";
import { LibraryFoldingProvider } from "../state/libraryFolding";
import { useCallPanels, useInstruction, useMemoryPanel, useSessionPanel, useTraceView } from "../state/panelContexts";
import { useTabMotion } from "./useTabMotion";

export interface WorkbenchHandle {
	togglePanel: (id: PanelId) => void;
	revealPanel: (id: PanelId) => void;
	floatActivePanel: () => void;
	saveLayout: () => void;
	resetLayout: () => void;
}

interface WorkbenchProps {
	ref?: React.Ref<WorkbenchHandle>;
	ready: boolean;
	rememberLayout: boolean;
	onPanelsChange: (open: Record<PanelId, boolean>) => void;
	onNotify: (msg: string) => void;
}

function showPanel(api: DockviewApi, id: PanelId) {
	if (!api.getPanel(id)) addPanelAtDefaultSlot(api, id);
	api.getPanel(id)?.api.setActive();
}

function CallTreeDockPanel({ containerApi }: IDockviewPanelProps) {
	const store = useCallPanels();
	const { jumpToStep } = useTraceView();
	const { workspace } = useSessionPanel();
	return (
		<CallTreePanel
			key={workspace.file?.id ?? "demo"}
			threads={workspace.session.threads}
			range={store.range}
			activeTid={store.activeTid}
			source={store.callRows}
			fileId={workspace.file?.id}
			demoNodes={store.activeTid === null ? undefined : workspace.callGraphsByTid[store.activeTid]?.nodes}
			selectedCall={store.selectedCall}
			onSelectTid={store.setActiveTid}
			onSelectCall={store.selectCall}
			onJumpStep={jumpToStep}
			onControlFlow={() => showPanel(containerApi, "controlflow")}
		/>
	);
}

function TraceDockPanel(_props: IDockviewPanelProps) {
	const store = useTraceView();
	const { selectedCall, selectCall } = useCallPanels();
	const { focusMemory, setStatusMessage } = useSessionPanel();
	return (
		<TracePanel
			rows={store.traceRows}
			ordinal={store.rowOrdinal}
			stepNavigation={store.stepNavigation}
			searching={store.searching}
			searchError={store.searchError}
			onRetrySearch={store.retrySearch}
			stepCount={store.stepCount}
			onJump={store.jumpToStep}
			selectedStep={store.selectedStep}
			selectedCall={selectedCall}
			filterKind={store.filterKind}
			searchQuery={store.searchQuery}
			onSelectRow={store.selectRow}
			onError={setStatusMessage}
			onFilterChange={store.setFilterKind}
			onSearchChange={store.setSearchQuery}
			onClearCallScope={() => selectCall(null)}
			onInspectMemory={(addr, size) => focusMemory(addr, size)}
		/>
	);
}

function CallGraphDockPanel({ containerApi }: IDockviewPanelProps) {
	const store = useCallPanels();
	const { workspace } = useSessionPanel();
	return (
		<CallGraphPanel
			source={store.callRows}
			selectedCall={store.selectedCall}
			fileId={workspace.file?.id}
			tid={store.activeTid}
			demoNodes={store.activeTid === null ? undefined : workspace.callGraphsByTid[store.activeTid]?.nodes}
			onControlFlow={node => { store.selectCall(node); showPanel(containerApi, "controlflow"); }}
			onSelectCall={store.selectCall}
		/>
	);
}

function ControlFlowDockPanel({ api, containerApi }: IDockviewPanelProps) {
	const subscribe = useCallback((notify: () => void) => {
		const sub = api.onDidVisibilityChange(notify);
		return () => sub.dispose();
	}, [api]);
	const visible = useSyncExternalStore(subscribe, () => api.isVisible);
	const { workspace } = useSessionPanel();
	const { selectedCall } = useCallPanels();
	const { jumpToStep } = useTraceView();
	if (!selectedCall) return <div className="cfg-empty graph-paper">
		<Workflow size={34} strokeWidth={1.5} aria-hidden="true" />
		<strong>No function selected</strong>
		<p>Select a call in Functions to view its control flow.</p>
	</div>;
	return <ControlFlowPanel key={`${workspace.file?.id ?? "demo"}/${selectedCall.tid}/${selectedCall.id}`}
		call={selectedCall}
		base={workspace.session.module_base} hz={workspace.session.meta?.cntfrq ?? workspace.session.capture?.subset?.cntfrq ?? undefined}
		lost={workspace.session.capture?.integrity === "partial"} visible={visible}
		onJump={step => { jumpToStep(step, true); showPanel(containerApi, "trace"); }}/>;
}

function RegistersDockPanel(_props: IDockviewPanelProps) {
	const { workspace, focusMemory } = useSessionPanel();
	const { selectedRow, currentRow, selectedStep, pending } = useInstruction();
	return (
		<RegisterPanel
			fileId={workspace.file?.id}
			row={selectedRow}
			selectedStep={selectedStep} pending={pending}
			onInspectMemory={currentRow ? focusMemory : undefined}
		/>
	);
}

function MemoryDockPanel({ api }: IDockviewPanelProps) {
	const subscribe = useCallback((notify: () => void) => {
		const listener = api.onDidVisibilityChange(notify);
		return () => listener.dispose();
	}, [api]);
	const visible = useSyncExternalStore(subscribe, () => api.isVisible);
	const store = useMemoryPanel();
	const { workspace, focusMemory } = useSessionPanel();
	const { currentRow, selectedStep } = useInstruction(visible && !store.memoryImage);
	const snapshot = useMemorySnapshot(visible, selectedStep);
	return (
		<MemoryPanel
			snapshot={snapshot}
			segments={workspace.memorySegments}
			row={currentRow}
			baseAddr={store.memoryBase}
			rows={store.memoryRows}
			onRowsChange={store.setMemoryRows}
			highlight={store.memoryHighlight}
			image={store.memoryImage}
			onExitImage={() => { store.setMemoryImage(false); store.clearMemoryHighlight(); }}
			onFocusMemory={(addr, length, kind) => focusMemory(addr, length, kind, store.memoryImage)}
			onClearHighlight={store.clearMemoryHighlight}
		/>
	);
}

const workbenchTheme = { ...themeLight, gap: 6 };
const tabIcons = { calltree: ListTree, trace: Braces, callgraph: GitFork, controlflow: Workflow, registers: Cpu, memory: Binary, strings: CaseSensitive, profiler: ChartNoAxesColumn, timeline: Activity, compare: Columns2, diagnostics: ListChecks, journal: History };

function PanelTab(props: IDockviewPanelHeaderProps) {
	const Icon = tabIcons[props.api.id as PanelId];
	return <div className="panel-tab">
		{Icon && <Icon size={14} strokeWidth={1.7} aria-hidden="true" />}
		<DockviewDefaultTab {...props} />
		<span className="panel-tab-indicator" aria-hidden="true" />
	</div>;
}

function GroupHeaderActions(props: IDockviewHeaderActionsProps) {
	useTabMotion(props.activePanel);
	if (props.group.api.location.type === "floating") {
		return null;
	}

	function handleFloat() {
		const panel = props.activePanel;
		if (!panel) {
			return;
		}
		props.containerApi.addFloatingGroup(panel, {
			width: 560,
			height: 360,
			x: 160,
			y: 110,
		});
	}

	return (
		<div className="flex h-full items-center pr-1.5">
			<md-icon-button
				type="button"
				onClick={handleFloat}
				title="Float panel"
				aria-label="Float panel"
			>
				<PictureInPicture2 className="h-3.5 w-3.5" />
			</md-icon-button>
		</div>
	);
}

const Report = lazy(() => import("../reports/ReportDock"));
function ReportDock(props: IDockviewPanelProps) {
	return <Suspense fallback={<p className="report-message">Loading tools…</p>}><Report {...props}/></Suspense>;
}

const DOCK_COMPONENTS: Record<string, React.FunctionComponent<IDockviewPanelProps>> = {
	calltree: CallTreeDockPanel,
	trace: TraceDockPanel,
	callgraph: CallGraphDockPanel,
	controlflow: ControlFlowDockPanel,
	registers: RegistersDockPanel,
	memory: MemoryDockPanel,
	strings: StringsPanel,
	profiler: ReportDock, timeline: ReportDock, compare: ReportDock, diagnostics: ReportDock, journal: ReportDock,
};

export const Workbench = memo(function Workbench({
	ref,
	ready,
	rememberLayout,
	onPanelsChange,
	onNotify,
}: WorkbenchProps) {
	const apiRef = useRef<DockviewApi | null>(null);
	const rememberRef = useRef<boolean>(rememberLayout);
	const { workspace } = useSessionPanel();

	useEffect(() => {
		rememberRef.current = rememberLayout;
	}, [rememberLayout]);

	const syncPanels = useCallback(() => {
		if (apiRef.current) {
			onPanelsChange(readOpenPanels(apiRef.current));
		}
	}, [onPanelsChange]);

	useImperativeHandle(
		ref,
		() => ({
			togglePanel(id: PanelId) {
				const api = apiRef.current;
				if (!api) {
					return;
				}
				const existing = api.getPanel(id);
				if (existing) {
					existing.api.close();
				} else {
					addPanelAtDefaultSlot(api, id);
					api.getPanel(id)?.api.setActive();
				}
				syncPanels();
			},
			revealPanel(id: PanelId) {
				const api = apiRef.current;
				if (!api) {
					return;
				}
				showPanel(api, id);
				syncPanels();
			},
			floatActivePanel() {
				const api = apiRef.current;
				const active = api?.activePanel;
				if (!api || !active || active.group.api.location.type === "floating") {
					return;
				}
				api.addFloatingGroup(active, { width: 560, height: 360, x: 180, y: 120 });
			},
			saveLayout() {
				if (apiRef.current) {
					saveStoredLayout(apiRef.current);
					onNotify("已保存当前窗口布局");
				}
			},
			resetLayout() {
				if (!apiRef.current) {
					return;
				}
				clearStoredLayout();
				applyDefaultLayout(apiRef.current);
				syncPanels();
				onNotify("已重置为默认布局");
			},
		}),
		[onNotify, syncPanels],
	);

	function handleReady(event: DockviewReadyEvent) {
		const api = event.api;
		apiRef.current = api;
		if (!rememberRef.current || !restoreStoredLayout(api)) {
			applyDefaultLayout(api);
		}
		syncPanels();

		api.onDidLayoutChange(() => {
			syncPanels();
			if (rememberRef.current) {
				saveStoredLayout(api);
			}
		});
	}

	return (
		<div data-ready={ready} className="cortex-dockview min-h-0 flex-1 overflow-hidden">
			<ControlFlowWorkspace workspace={workspace} report={onNotify}><LibraryFoldingProvider>
				<DockviewReact
					theme={workbenchTheme}
					defaultTabComponent={PanelTab}
					components={DOCK_COMPONENTS}
					rightHeaderActionsComponent={GroupHeaderActions}
					dndStrategy="pointer"
					floatingGroupBounds="boundedWithinViewport"
					onReady={handleReady}
				/>
			</LibraryFoldingProvider></ControlFlowWorkspace>
		</div>
	);
});
