import { useReports } from "../reports/Workspace";
import { ChartNoAxesColumn, Columns2, Pin, PencilLine, Workflow } from "lucide-react";
import type { KeyboardEvent, MouseEvent } from "react";
import type { CallNode } from "../lib/types";
import { keyboardContextMenu, useContextMenu } from "../chrome/ContextMenu";
import { useNotebook } from "./Notebook";

export function useFunctionMenu(openFlow: (node: CallNode) => void) {
	const { actions } = useNotebook();
	const menu = useContextMenu();
	const { ready, baseline, compare, setBaseline } = useReports();
	return (node: CallNode) => ({
		"aria-haspopup": "menu" as const,
		onContextMenu: (event: MouseEvent<Element>) => menu(event, [
			actions && { icon: PencilLine, label: "Rename function…", shortcut: "F2", run: () => actions.rename(node) },
			{ icon: Workflow, label: "Open Control Flow", run: () => openFlow(node) },
			ready && { icon: ChartNoAxesColumn, label: "Compare invocations", run: () => compare(node) },
			ready && { icon: Pin, label: "Set as baseline", run: () => { setBaseline(node); compare(node); } },
			ready && !!baseline && baseline.target_va === node.target_va && { icon: Columns2, label: "Compare with baseline", run: () => compare(node, true) },
		]),
		onKeyDown: (event: KeyboardEvent<Element>) => {
			if (keyboardContextMenu(event)) return;
			if (event.key === "F2" && actions) {
				event.preventDefault();
				event.stopPropagation();
				actions.rename(node);
			}
		},
	});
}
