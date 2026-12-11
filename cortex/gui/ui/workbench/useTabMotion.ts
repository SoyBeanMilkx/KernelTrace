import type { IDockviewPanel } from "dockview-react";
import { useLayoutEffect, useRef } from "react";

export function useTabMotion(panel: IDockviewPanel | undefined) {
	const previous = useRef<IDockviewPanel | undefined>(undefined);

	useLayoutEffect(() => {
		const old = previous.current;
		previous.current = panel;
		if (!panel || !old || old === panel || old.group !== panel.group) return;
		if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
		const body = panel.view.content.element;
		const tabs = panel.group.panels;
		body.style.setProperty("--panel-offset", tabs.indexOf(panel) < tabs.indexOf(old) ? "-12px" : "12px");
		body.classList.add("dock-panel-enter");
		const indicator = (id: string) => panel.group.element.querySelector<HTMLElement>(
			`[role="tab"][data-tab-panel-id="${CSS.escape(id)}"] .panel-tab-indicator`,
		);
		const from = indicator(old.id);
		const to = indicator(panel.id);
		if (from?.isConnected && to?.isConnected) {
			const a = from.getBoundingClientRect();
			from.classList.remove("dock-tab-glide");
			to.classList.remove("dock-tab-glide");
			const b = to.getBoundingClientRect();
			if (a.width && b.width && Math.abs(a.y - b.y) < 2) {
				to.style.setProperty("--ink-offset", `${a.x - b.x}px`);
				to.style.setProperty("--ink-scale", String(a.width / b.width));
				to.classList.add("dock-tab-glide");
			}
		}
		return () => {
			body.classList.remove("dock-panel-enter");
			body.style.removeProperty("--panel-offset");
		};
	}, [panel]);
}
