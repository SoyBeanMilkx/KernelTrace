import { createContext, useCallback, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from "react";
import { afterSurfaceTransition } from "./surfaceMotion";

export interface DialogSurface {
	label: string;
	children: ReactNode;
	className?: string;
	initialFocus?: RefObject<HTMLElement | null>;
	onDismiss?: () => void;
	onExited?: () => void;
}

interface Entry {
	id: string;
	surface: DialogSurface;
	closing: boolean;
}

export const Dialogs = createContext<{
	show: (id: string, surface: DialogSurface) => void;
	hide: (id: string) => void;
} | null>(null);

function DialogCard({ entry, active, remove }: {
	entry: Entry; active: boolean; remove: (id: string) => void;
}) {
	const card = useRef<HTMLElement>(null);
	const { id, closing, surface } = entry;
	const { onExited } = surface;
	useLayoutEffect(() => {
		if (closing) return afterSurfaceTransition(card.current!, () => {
			remove(id);
			onExited?.();
		});
	}, [closing, id, onExited, remove]);
	return <section ref={card} id={id} tabIndex={-1} inert={!active} data-active={active || undefined}
		className={`surface-dialog ${surface.className ?? ""}`}>{surface.children}</section>;
}

export function DialogLayer({ children }: { children: ReactNode }) {
	const [entries, setEntries] = useState<Entry[]>([]);
	const dialog = useRef<HTMLDialogElement>(null);
	const backdropPress = useRef(false);
	const lastFocus = useRef(new WeakMap<Element, HTMLElement>());
	const actions = useMemo(() => ({
		show(id: string, surface: DialogSurface) {
			setEntries(all => {
				const entry = { id, surface, closing: false };
				return all.some(e => e.id === id)
					? all.map(e => e.id === id ? entry : e)
					: [...all, entry];
			});
		},
		hide(id: string) {
			setEntries(all => all.map(e => e.id === id ? { ...e, closing: true } : e));
		},
	}), []);
	const remove = useCallback((id: string) => {
		setEntries(all => all.filter(e => e.id !== id || !e.closing));
	}, []);
	const active = entries.filter(e => !e.closing).at(-1);
	const present = entries.length > 0;
	const focus = active?.surface.initialFocus;
	const id = active?.id;
	useLayoutEffect(() => {
		const el = dialog.current!;
		if (!present) {
			if (el.open) return afterSurfaceTransition(el, () => el.close());
			return;
		}
		const card = id && el.ownerDocument.getElementById(id);
		const previous = card && lastFocus.current.get(card);
		if (!el.open) el.showModal();
		if (card) {
			(previous && card.contains(previous) ? previous : focus?.current ?? card).focus({ preventScroll: true });
		}
	}, [present, id, focus]);
	return <Dialogs.Provider value={actions}>{children}
		<dialog ref={dialog} className="dialog-layer" aria-label={(active ?? entries.at(-1))?.surface.label}
			data-visible={!!active || undefined}
			onFocusCapture={e => {
				const card = e.target.closest(".surface-dialog");
				if (card && e.target !== card) lastFocus.current.set(card, e.target);
			}}
			onCancel={e => { e.preventDefault(); active?.surface.onDismiss?.(); }}
			onPointerDown={e => { backdropPress.current = e.target === e.currentTarget; }}
			onClick={e => { if (backdropPress.current && e.target === e.currentTarget) active?.surface.onDismiss?.(); }}>
			{entries.map(entry => <DialogCard key={entry.id} entry={entry} active={id === entry.id} remove={remove}/>)}
		</dialog>
	</Dialogs.Provider>;
}
