import { DockviewApi, SerializedDockview } from "dockview-react";
import { PanelId } from "./types";

const LAYOUT_STORAGE_KEY = "cortex.gui.layout.v1";

export const PANEL_TITLES: Record<PanelId, string> = {
	calltree: "Functions",
	trace: "Trace View",
	callgraph: "Call Graph",
	registers: "Registers",
	memory: "Memory",
};

export const INITIAL_OPEN_PANELS: Record<PanelId, boolean> = {
	calltree: true,
	trace: true,
	callgraph: true,
	registers: true,
	memory: true,
};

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
		initialWidth: 245,
		position: { referencePanel: "trace", direction: "left" },
	});
	api.addPanel({
		id: "registers",
		component: "registers",
		title: PANEL_TITLES.registers,
		initialWidth: 320,
		position: { referencePanel: "trace", direction: "right" },
	});
	api.addPanel({
		id: "memory",
		component: "memory",
		title: PANEL_TITLES.memory,
		initialHeight: 240,
		position: { referencePanel: "trace", direction: "below" },
	});
	tracePanel.api.setActive();
}

export function addPanelAtDefaultSlot(api: DockviewApi, id: PanelId) {
	const hasTrace = api.getPanel("trace") !== undefined;
	if (id === "calltree" && hasTrace) {
		api.addPanel({
			id,
			component: id,
			title: PANEL_TITLES[id],
			initialWidth: 245,
			position: { referencePanel: "trace", direction: "left" },
		});
	} else if (id === "registers" && hasTrace) {
		api.addPanel({
			id,
			component: id,
			title: PANEL_TITLES[id],
			initialWidth: 320,
			position: { referencePanel: "trace", direction: "right" },
		});
	} else if (id === "memory" && hasTrace) {
		api.addPanel({
			id,
			component: id,
			title: PANEL_TITLES[id],
			initialHeight: 240,
			position: { referencePanel: "trace", direction: "below" },
		});
	} else if (id === "callgraph" && hasTrace) {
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
	return {
		calltree: api.getPanel("calltree") !== undefined,
		trace: api.getPanel("trace") !== undefined,
		callgraph: api.getPanel("callgraph") !== undefined,
		registers: api.getPanel("registers") !== undefined,
		memory: api.getPanel("memory") !== undefined,
	};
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
		if (!raw) {
			return false;
		}
		api.fromJSON(JSON.parse(raw) as SerializedDockview);
		return true;
	} catch {
		return false;
	}
}

export function clearStoredLayout() {
	try {
		window.localStorage.removeItem(LAYOUT_STORAGE_KEY);
	} catch {
		return;
	}
}
