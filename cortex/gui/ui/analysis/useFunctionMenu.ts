import type { KeyboardEvent, MouseEvent } from "react";
import type { CallNode } from "../lib/types";
import { keyboardContextMenu, useContextMenu } from "../chrome/ContextMenu";
import { useNotebook } from "./Notebook";

export function useFunctionMenu(openFlow: (node: CallNode) => void) {
	const { actions } = useNotebook();
	const menu = useContextMenu();
	return (node: CallNode) => ({
		"aria-haspopup": "menu" as const,
		onContextMenu: (event: MouseEvent<Element>) => menu(event, [
			actions && { label: "Rename function…", shortcut: "F2", run: () => actions.rename(node) },
			{ label: "Open Control Flow", run: () => openFlow(node) },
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
