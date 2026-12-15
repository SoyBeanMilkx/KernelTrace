import type { IDockviewHeaderActionsProps } from "dockview-react";
import { useLayoutEffect } from "react";

export function useTabMotion(group: IDockviewHeaderActionsProps["group"]) {
	useLayoutEffect(() => {
		let previous = group.activePanel?.id;
		let body: HTMLElement | undefined;
		const indicator = (id: string) => group.element.querySelector<HTMLElement>(
			`[role="tab"][data-tab-panel-id="${CSS.escape(id)}"] .panel-tab-indicator`,
		);
		const listener = group.api.onDidActivePanelChange(({ panel }) => {
			const old = previous;
			previous = panel.id;
			body?.classList.remove("dock-panel-enter");
			if (!old || old === panel.id || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
			body = panel.view.content.element;
			body.classList.add("dock-panel-enter");

			const from = indicator(old);
			const to = indicator(panel.id);
			if (!from?.isConnected || !to?.isConnected) return;
			const a = from.getBoundingClientRect();
			from.classList.remove("dock-tab-glide");
			to.classList.remove("dock-tab-glide");
			const b = to.getBoundingClientRect();
			if (!a.width || !b.width || Math.abs(a.y - b.y) >= 2) return;
			to.style.setProperty("--ink-offset", `${a.x - b.x}px`);
			to.style.setProperty("--ink-scale", String(a.width / b.width));
			to.classList.add("dock-tab-glide");
		});
		return () => {
			listener.dispose();
			body?.classList.remove("dock-panel-enter");
		};
	}, [group]);
}
