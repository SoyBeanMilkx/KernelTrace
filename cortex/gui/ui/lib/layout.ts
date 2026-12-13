import { DockviewApi, SerializedDockview } from "dockview-react";
import { PanelId } from "./types";

const LAYOUT_STORAGE_KEY = "cortex.gui.layout.v2";
const LEGACY_LAYOUT_KEY = "cortex.gui.layout.v1";

export const PANEL_TITLES: Record<PanelId, string> = {
	calltree: "Functions",
	trace: "Trace View",
	callgraph: "Call Graph",
	controlflow: "Control Flow",
	registers: "Registers",
	memory: "Memory",
	strings: "Strings",
	profiler: "Profiler",
	timeline: "Timeline",
	compare: "Invocations",
	diagnostics: "Diagnostics",
	journal: "Workspace",
};

export const INITIAL_OPEN_PANELS: Record<PanelId, boolean> = {
	calltree: true,
	trace: true,
	callgraph: true,
	controlflow: true,
	registers: true,
	memory: true,
	strings: true,
	profiler: true, timeline: false, compare: false, diagnostics: false, journal: false,
};

function sidePanelWidth(api: DockviewApi, panel: "calltree" | "registers") {
	const width = api.width || window.innerWidth;
	return panel === "calltree" ? Math.min(245, Math.round(width * 0.19)) : Math.min(320, Math.round(width * 0.23));
}

function memoryPanelHeight(api: DockviewApi) {
	return Math.round((api.height || window.innerHeight) / 3);
}

export function applyDefaultLayout(api: DockviewApi) {
	api.clear();
	const tracePanel = api.addPanel({
		id: "trace",
		component: "trace",
		title: PANEL_TITLES.trace,
	});
	api.addPanel({
		id: "callgraph",
		component: "callgraph",
		title: PANEL_TITLES.callgraph,
		position: { referencePanel: "trace", direction: "within" },
	});
	api.addPanel({
		id: "calltree",
		component: "calltree",
		title: PANEL_TITLES.calltree,
		initialWidth: sidePanelWidth(api, "calltree"),
		position: { referencePanel: "trace", direction: "left" },
	});
	api.addPanel({
		id: "registers",
		component: "registers",
		title: PANEL_TITLES.registers,
		initialWidth: sidePanelWidth(api, "registers"),
		position: { referencePanel: "trace", direction: "right" },
	});
	api.addPanel({
		id: "memory",
		component: "memory",
		title: PANEL_TITLES.memory,
		initialHeight: memoryPanelHeight(api),
		position: { referencePanel: "trace", direction: "below" },
	});
	addPanelAtDefaultSlot(api, "strings");
	addPanelAtDefaultSlot(api, "controlflow");
	addPanelAtDefaultSlot(api, "profiler");
	tracePanel.api.setActive();
}

export function addPanelAtDefaultSlot(api: DockviewApi, id: PanelId) {
	const hasTrace = api.getPanel("trace") !== undefined;
	const lower = id === "diagnostics" || id === "journal";
	const sibling = lower ? api.getPanel("memory") ?? api.getPanel("strings") : id === "strings" ? api.getPanel("memory") : id === "memory" ? api.getPanel("strings") : undefined;
	if (id === "timeline" && hasTrace) {
		api.addPanel({ id, component: id, title: PANEL_TITLES[id], initialHeight: 188, minimumHeight: 158,
			position: { referencePanel: "trace", direction: "above" } });
	} else if (sibling) {
		api.addPanel({
			id, component: id, title: PANEL_TITLES[id],
			minimumHeight: lower ? 164 : undefined,
			inactive: true,
			position: {
				referencePanel: sibling,
				direction: "within",
				index: lower ? sibling.group.panels.length : sibling.group.panels.indexOf(sibling) + (id === "strings" ? 1 : 0),
			},
		});
	} else if (id === "calltree" && hasTrace) {
		api.addPanel({
			id,
			component: id,
			title: PANEL_TITLES[id],
			initialWidth: sidePanelWidth(api, "calltree"),
			position: { referencePanel: "trace", direction: "left" },
		});
	} else if (id === "registers" && hasTrace) {
		api.addPanel({
			id,
			component: id,
			title: PANEL_TITLES[id],
			initialWidth: sidePanelWidth(api, "registers"),
			position: { referencePanel: "trace", direction: "right" },
		});
	} else if ((lower || id === "memory" || id === "strings") && hasTrace) {
		api.addPanel({
			id,
			component: id,
			title: PANEL_TITLES[id],
			initialHeight: memoryPanelHeight(api),
			position: { referencePanel: "trace", direction: "below" },
		});
	} else if ((id === "callgraph" || id === "controlflow" || id === "profiler" || id === "compare") && hasTrace) {
		api.addPanel({
			id,
			component: id,
			title: PANEL_TITLES[id],
			position: { referencePanel: "trace", direction: "within" },
		});
	} else {
		api.addPanel({
			id,
			component: id,
			title: PANEL_TITLES[id],
		});
	}
}

export function readOpenPanels(api: DockviewApi): Record<PanelId, boolean> {
	return Object.fromEntries(Object.keys(PANEL_TITLES).map(id => [id, !!api.getPanel(id)])) as Record<PanelId, boolean>;
}

export function saveStoredLayout(api: DockviewApi) {
	try {
		window.localStorage.setItem(LAYOUT_STORAGE_KEY, JSON.stringify(api.toJSON()));
	} catch {
		return;
	}
}

export function restoreStoredLayout(api: DockviewApi): boolean {
	try {
		const raw = window.localStorage.getItem(LAYOUT_STORAGE_KEY);
		const saved = raw ?? window.localStorage.getItem(LEGACY_LAYOUT_KEY);
		if (!saved) {
			return false;
		}
		api.fromJSON(JSON.parse(saved) as SerializedDockview);
		if (!raw) {
			const active = api.activePanel;
			addPanelAtDefaultSlot(api, "strings");
			active?.api.setActive();
			saveStoredLayout(api);
		}
		return true;
	} catch {
		return false;
	}
}

export function clearStoredLayout() {
	try {
		window.localStorage.removeItem(LAYOUT_STORAGE_KEY);
		window.localStorage.removeItem(LEGACY_LAYOUT_KEY);
	} catch {
		return;
	}
}
