import { ArrowDown01, ArrowDownAZ, ArrowDownWideNarrow, Check, ListTree } from "lucide-react";
import { useEffect, useId, useState } from "react";
import type { CallSort } from "../lib/types";

const orders = {
	call: { label: "Call order", icon: ArrowDown01 },
	name: { label: "Name A–Z", icon: ArrowDownAZ },
	steps: { label: "Executed steps ↓", icon: ArrowDownWideNarrow },
} as const;

const storageKey = "cortex.gui.callList";

function readPreferences(): { indent: boolean; sort: CallSort } {
	try {
		const value = JSON.parse(localStorage.getItem(storageKey) ?? "{}");
		return { indent: value.layout === "tree", sort: value.sort === "name" || value.sort === "steps" ? value.sort : "call" };
	} catch {
		return { indent: false, sort: "call" };
	}
}

export function useCallListPreferences() {
	const [preferences, setPreferences] = useState(readPreferences);
	useEffect(() => {
		const layout = preferences.indent ? "tree" : "flat";
		try { localStorage.setItem(storageKey, JSON.stringify({ layout, sort: preferences.sort })); } catch { /* Storage may be unavailable. */ }
	}, [preferences]);
	return [preferences, setPreferences] as const;
}

interface Props {
	indent: boolean;
	sort: CallSort;
	onIndent: () => void;
	onSort: (order: CallSort) => void;
}

export function CallListTools({ indent, sort, onIndent, onSort }: Props) {
	const anchor = useId();
	const [open, setOpen] = useState(false);
	const Icon = orders[sort].icon;
	return <div className="call-list-tools flex shrink-0 items-center gap-1">
		<button type="button" className="text-action" aria-label="Indent calls" title="Indent calls by depth"
			aria-pressed={indent} onClick={onIndent}><ListTree size={16} aria-hidden="true" /></button>
		<button id={anchor} type="button" className="text-action" aria-label="Sort calls" title={`Sort calls · ${orders[sort].label}`}
			aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}
			onKeyDown={event => {
				if (event.key === "ArrowDown") { event.preventDefault(); setOpen(true); }
			}}><Icon size={16} aria-hidden="true" /></button>
		<md-menu anchor={anchor} positioning="popover" anchorCorner="end-end" menuCorner="start-end" yOffset={4}
			aria-label="Sort calls" open={open} defaultFocus="first-item" quick={window.matchMedia("(prefers-reduced-motion: reduce)").matches}
			onclosed={event => { if (!(event.currentTarget as HTMLElementTagNameMap["md-menu"]).open) setOpen(false); }}>
			{(Object.keys(orders) as CallSort[]).map(order => <md-menu-item key={order}
				role="menuitemradio" aria-checked={sort === order} onClick={() => { onSort(order); setOpen(false); }}>
				<span slot="start" className="menu-check">{sort === order && <Check size={15} />}</span>
				<span slot="headline">{orders[order].label}</span>
			</md-menu-item>)}
		</md-menu>
	</div>;
}
