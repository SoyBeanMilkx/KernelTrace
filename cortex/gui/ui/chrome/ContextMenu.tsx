import { createContext, useCallback, useContext, useLayoutEffect, useRef, useState, type MouseEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Copy, type LucideIcon } from "lucide-react";
import { afterSurfaceTransition } from "./surfaceMotion";

export interface ContextAction {
	icon: LucideIcon;
	label: string;
	run: () => void;
	shortcut?: string;
}
export type ContextGroup = (ContextAction | undefined | false | null)[];
interface Menu {
	target: Element;
	trigger: Element;
	x: number;
	y: number;
	groups: ContextAction[][];
	closing?: boolean;
}

const Context = createContext<(event: MouseEvent<Element>, ...groups: ContextGroup[]) => void>(() => {});
export const useContextMenu = () => useContext(Context);

export function ContextMenus({ children }: { children: ReactNode }) {
	const [menu, setMenu] = useState<Menu>();
	const show = useCallback((event: MouseEvent<Element>, ...groups: ContextGroup[]) => {
		if (event.defaultPrevented) return;
		const target = event.currentTarget;
		const selection = target.ownerDocument.getSelection();
		if (selection?.rangeCount && !selection.isCollapsed && selection.getRangeAt(0).intersectsNode(target)) {
			const text = selection.toString();
			groups.push([{ icon: Copy, label: "Copy selection", run: () => { void navigator.clipboard.writeText(text); } }]);
		}
		const actions = groups.map(group => group.filter((a): a is ContextAction => !!a)).filter(group => group.length);
		if (!actions.length) return;
		event.preventDefault();
		event.stopPropagation();
		const bounds = target.getBoundingClientRect();
		const pointer = event.clientX !== 0 || event.clientY !== 0;
		const trigger = (event.target as Element).closest?.("button, [tabindex]") ?? target;
		setMenu({ target, trigger, x: pointer ? event.clientX : bounds.left + 8, y: pointer ? event.clientY : bounds.bottom, groups: actions });
	}, []);
	const close = useCallback(() => setMenu(m => m && !m.closing ? { ...m, closing: true } : m), []);
	const remove = useCallback(() => setMenu(m => m?.closing ? undefined : m), []);
	return <Context.Provider value={show}>{children}{menu && createPortal(
		<ActionMenu menu={menu} close={close} remove={remove}/>, menu.target.closest("dialog[open]") ?? menu.target.ownerDocument.body
	)}</Context.Provider>;
}

export function keyboardContextMenu(e: React.KeyboardEvent<Element>) {
	if (e.key !== "ContextMenu" && !(e.shiftKey && e.key === "F10")) return false;
	const target = e.target as Element;
	const win = target.ownerDocument.defaultView!;
	const event = new win.MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2 });
	if (target.dispatchEvent(event)) return false;
	e.preventDefault();
	e.stopPropagation();
	return true;
}

function ActionMenu({ menu, close, remove }: { menu: Menu; close: () => void; remove: () => void }) {
	const box = useRef<HTMLDivElement>(null);
	const restore = () => {
		const target = menu.trigger as HTMLElement | SVGElement;
		if (target.isConnected) target.focus?.({ preventScroll: true });
	};
	useLayoutEffect(() => {
		const el = box.current!, doc = el.ownerDocument, win = doc.defaultView!;
		if (menu.closing) return afterSurfaceTransition(el, remove);
		const pad = 6;
		const fit = (point: number, extent: number, limit: number) => Math.max(pad, Math.min(point, limit - extent - pad));
		const x = fit(menu.x, el.offsetWidth, win.innerWidth), y = fit(menu.y, el.offsetHeight, win.innerHeight);
		el.style.left = x + "px";
		el.style.top = y + "px";
		el.style.transformOrigin = (menu.x - x) + "px " + (menu.y - y) + "px";
		menu.target.setAttribute("data-context-target", "");
		el.querySelector("button")?.focus({ preventScroll: true });
		const outside = (e: Event) => { if (!el.contains(e.target as Node)) close(); };
		doc.addEventListener("pointerdown", outside, true);
		doc.addEventListener("scroll", outside, true);
		win.addEventListener("blur", close);
		win.addEventListener("resize", close);
		return () => {
			menu.target.removeAttribute("data-context-target");
			doc.removeEventListener("pointerdown", outside, true);
			doc.removeEventListener("scroll", outside, true);
			win.removeEventListener("blur", close);
			win.removeEventListener("resize", close);
		};
	}, [menu, close, remove]);
	return <div ref={box} role="menu" aria-label="Context actions" className="context-actions" inert={menu.closing}
		onContextMenu={e => e.preventDefault()} onKeyDown={e => {
			e.stopPropagation();
			if (e.key === "Escape" || e.key === "Tab") {
				if (e.key === "Escape") e.preventDefault();
				restore(); close(); return;
			}
			const items = Array.from(e.currentTarget.querySelectorAll("button"));
			const at = items.indexOf(e.target as HTMLButtonElement);
			let next: number;
			switch (e.key) {
				case "ArrowDown": next = (at + 1) % items.length; break;
				case "ArrowUp": next = (at + items.length - 1) % items.length; break;
				case "Home": next = 0; break;
				case "End": next = items.length - 1; break;
				default: return;
			}
			e.preventDefault(); items[next].focus();
		}}>
		{menu.groups.map(group => <div role="group" key={group[0].label}>{group.map(action =>
			<button type="button" role="menuitem" tabIndex={-1} key={action.label}
				onClick={() => { restore(); close(); action.run(); }}>
				<action.icon size={16} aria-hidden="true" />{action.label}{action.shortcut && <kbd>{action.shortcut}</kbd>}
			</button>)}</div>)}
	</div>;
}
