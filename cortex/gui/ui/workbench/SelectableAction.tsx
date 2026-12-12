import type { ComponentPropsWithoutRef, MouseEvent } from "react";

export function keepTextSelection(event: MouseEvent<HTMLElement>) {
	if (!event.detail) return;
	const element = event.currentTarget;
	const selection = element.ownerDocument.getSelection();
	if (selection?.rangeCount && !selection.isCollapsed && selection.getRangeAt(0).intersectsNode(element)) {
		event.stopPropagation();
	}
}

export function SelectableAction({ className = "", onKeyDown, ...props }: ComponentPropsWithoutRef<"span">) {
	return <span {...props} role="button" tabIndex={0} className={`cursor-text select-text ${className}`}
		onClickCapture={keepTextSelection}
		onKeyDown={event => {
			onKeyDown?.(event);
			if (event.defaultPrevented) return;
			if (event.key !== "Enter" && event.key !== " ") return;
			event.preventDefault();
			if (event.key === "Enter") event.currentTarget.click();
		}}
		onKeyUp={event => {
			if (event.key === " ") {
				event.preventDefault();
				event.currentTarget.click();
			}
		}} />;
}
