import { ArrowRight } from "lucide-react";
import { useId, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useSessionPanel } from "../state/panelContexts";
import { SelectableAction } from "../workbench/SelectableAction";

const modifier = navigator.platform.startsWith("Mac") ? "⌘" : "Ctrl";

export function InspectionAddress({ address }: { address: string }) {
	const { focusMemory } = useSessionPanel();
	const [anchor, setAnchor] = useState<HTMLSpanElement | null>(null);
	const [mode, setMode] = useState<"hover" | "modified" | "keyboard">("hover");
	const keyboard = mode === "keyboard";
	const hint = useRef<HTMLDivElement>(null);
	const id = useId();
	const hide = () => setAnchor(null);

	useLayoutEffect(() => {
		if (!anchor) return;
		const tip = hint.current!;
		const rect = anchor.getBoundingClientRect();
		const gap = 8;
		const x = rect.right + tip.offsetWidth + 2 * gap <= window.innerWidth
			? rect.right + gap : rect.left - tip.offsetWidth - gap;
		const y = rect.top + (rect.height - tip.offsetHeight) / 2;
		tip.style.left = Math.max(gap, x) + "px";
		tip.style.top = Math.max(gap, Math.min(y, window.innerHeight - tip.offsetHeight - gap)) + "px";
		function update(e: KeyboardEvent) {
			if (e.key === "Escape") hide();
			else if (!keyboard) setMode(e.ctrlKey || e.metaKey ? "modified" : "hover");
		}
		const controller = new AbortController();
		const { signal } = controller;
		window.addEventListener("keydown", update, { signal });
		window.addEventListener("keyup", update, { signal });
		window.addEventListener("blur", hide, { signal });
		window.addEventListener("resize", hide, { signal });
		window.addEventListener("scroll", hide, { signal, capture: true });
		return () => controller.abort();
	}, [anchor, keyboard]);

	return <>
		<SelectableAction className="inspection-address" data-modified={anchor && mode === "modified" ? "" : undefined}
			aria-label={`Show ${address} in Memory at the selected step`} aria-describedby={anchor ? id : undefined}
			onPointerEnter={e => {
				if (e.buttons || e.pointerType === "touch") return;
				setMode(e.ctrlKey || e.metaKey ? "modified" : "hover");
				setAnchor(e.currentTarget);
			}}
			onFocus={e => {
				if (!e.currentTarget.matches(":focus-visible")) return;
				setMode("keyboard");
				setAnchor(e.currentTarget);
			}}
			onBlur={hide} onPointerLeave={hide} onPointerDown={hide}
			onClick={e => {
				if (e.detail && !e.ctrlKey && !e.metaKey) return;
				hide();
				focusMemory(BigInt(address));
			}}>{address}</SelectableAction>
		{anchor && createPortal(<div ref={hint} role="tooltip" id={id} className="address-hint">
			{keyboard ? <kbd>Enter</kbd> : <><kbd>{modifier}</kbd> + Click</>}
			<ArrowRight size={13} aria-hidden="true" /> Memory at selected step
		</div>, anchor.ownerDocument.body)}
	</>;
}
