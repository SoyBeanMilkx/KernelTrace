import {
	DockviewApi,
	DockviewReact,
	DockviewReadyEvent,
	IDockviewHeaderActionsProps,
	IDockviewPanelProps,
	themeLight,
} from "dockview-react";
import { PictureInPicture2 } from "lucide-react";
import { useCallback, useEffect, useImperativeHandle, useRef } from "react";
import {
	addPanelAtDefaultSlot,
	applyDefaultLayout,
	clearStoredLayout,
	readOpenPanels,
	restoreStoredLayout,
	saveStoredLayout,
} from "../lib/layout";
import { PanelId } from "../lib/types";
import { CallGraphPanel } from "../panels/CallGraphPanel";
import { CallTreePanel } from "../panels/CallTreePanel";
import { RegisterPanel } from "../panels/RegisterPanel";
import { TracePanel } from "../panels/TracePanel";
import { MemoryPanel } from "../panels/memory/MemoryPanel";
import { useTrace } from "../state/trace";

export interface WorkbenchHandle {
	togglePanel: (id: PanelId) => void;
	revealPanel: (id: PanelId) => void;
	floatActivePanel: () => void;
	saveLayout: () => void;
	resetLayout: () => void;
}

interface WorkbenchProps {
	ref?: React.Ref<WorkbenchHandle>;
	rememberLayout: boolean;
	onPanelsChange: (open: Record<PanelId, boolean>) => void;
	onNotify: (msg: string) => void;
}

function CallTreeDockPanel(_props: IDockviewPanelProps) {
	const store = useTrace();
	return (
		<CallTreePanel
			threads={store.workspace.session.threads}
			activeTid={store.activeTid}
			nodes={store.callGraph.nodes}
			selectedCallId={store.selectedCallId}
			selectedCall={store.selectedCall}
			onSelectTid={store.setActiveTid}
			onSelectCall={store.selectCall}
			onJumpStep={store.setSelectedStep}
		/>
	);
}

function TraceDockPanel(_props: IDockviewPanelProps) {
	const store = useTrace();
	return (
		<TracePanel
			rows={store.filteredSteps}
			selectedStep={store.selectedStep}
			selectedCall={store.selectedCall}
			filterKind={store.filterKind}
			searchQuery={store.searchQuery}
			onSelectStep={store.setSelectedStep}
			onFilterChange={store.setFilterKind}
			onSearchChange={store.setSearchQuery}
			onClearCallScope={() => store.selectCall(null, false)}
			onInspectMemory={(addr, size) => store.focusMemory(addr, size)}
		/>
	);
}

function CallGraphDockPanel(_props: IDockviewPanelProps) {
	const store = useTrace();
	return (
		<CallGraphPanel
			graph={store.callGraph}
			selectedCallId={store.selectedCallId}
			onSelectCall={(id) => store.selectCall(id, true)}
		/>
	);
}

function RegistersDockPanel(_props: IDockviewPanelProps) {
	const store = useTrace();
	return (
		<RegisterPanel
			row={store.selectedRow}
			onInspectMemory={(addr, size) => store.focusMemory(addr, size)}
		/>
	);
}

function MemoryDockPanel(_props: IDockviewPanelProps) {
	const store = useTrace();
	return (
		<MemoryPanel
			snapshot={store.memorySnapshot}
			segments={store.workspace.memorySegments}
			row={store.selectedRow}
			baseAddr={store.memoryBase}
			highlight={store.memoryHighlight}
			onFocusMemory={store.focusMemory}
			onClearHighlight={store.clearMemoryHighlight}
		/>
	);
}

function GroupHeaderActions(props: IDockviewHeaderActionsProps) {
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
			<button
				type="button"
				onClick={handleFloat}
				title="Float panel"
				className="flex h-5 w-5 items-center justify-center rounded-xs text-[#6b7280] hover:bg-[#e3e8f0] hover:text-[#111827]"
			>
				<PictureInPicture2 className="h-3.5 w-3.5" />
			</button>
		</div>
	);
}

const DOCK_COMPONENTS: Record<string, React.FunctionComponent<IDockviewPanelProps>> = {
	calltree: CallTreeDockPanel,
	trace: TraceDockPanel,
	callgraph: CallGraphDockPanel,
	registers: RegistersDockPanel,
	memory: MemoryDockPanel,
};

export function Workbench({
	ref,
	rememberLayout,
	onPanelsChange,
	onNotify,
}: WorkbenchProps) {
	const apiRef = useRef<DockviewApi | null>(null);
	const rememberRef = useRef<boolean>(rememberLayout);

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
				const existing = api.getPanel(id);
				if (existing) {
					existing.api.setActive();
				} else {
					addPanelAtDefaultSlot(api, id);
					api.getPanel(id)?.api.setActive();
				}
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
		<div className="cortex-dockview min-h-0 flex-1 overflow-hidden">
			<DockviewReact
				theme={themeLight}
				components={DOCK_COMPONENTS}
				rightHeaderActionsComponent={GroupHeaderActions}
				dndStrategy="pointer"
				floatingGroupBounds="boundedWithinViewport"
				onReady={handleReady}
			/>
		</div>
	);
}
