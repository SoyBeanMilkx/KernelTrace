import { Check, ListFilter } from "lucide-react";
import { useEffect, useId, useState } from "react";
import type { CallSort } from "../lib/types";

const orders = {
	call: "Call order",
	name: "Name A–Z",
	steps: "Executed steps ↓",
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
	return <div className="call-list-tools shrink-0">
		<button id={anchor} type="button" className="text-action" aria-label="Function list options" title="Function list options"
			aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}
			onKeyDown={event => {
				if (event.key === "ArrowDown") { event.preventDefault(); setOpen(true); }
			}}><ListFilter size={16} aria-hidden="true" /></button>
		<md-menu anchor={anchor} positioning="popover" anchorCorner="end-end" menuCorner="start-end" yOffset={4}
			aria-label="Function list options" open={open} defaultFocus="first-item" quick={window.matchMedia("(prefers-reduced-motion: reduce)").matches}
			onclosed={event => { if (!(event.currentTarget as HTMLElementTagNameMap["md-menu"]).open) setOpen(false); }}>
			<md-menu-item role="menuitemcheckbox" aria-checked={indent} onClick={() => { onIndent(); setOpen(false); }}>
				<span slot="start" className="menu-check">{indent && <Check size={15}/>}</span>
				<span slot="headline">Indent calls by depth</span>
			</md-menu-item>
			<div className="menu-divider" role="separator"/>
			{(Object.keys(orders) as CallSort[]).map(order => <md-menu-item key={order}
				role="menuitemradio" aria-checked={sort === order} onClick={() => { onSort(order); setOpen(false); }}>
				<span slot="start" className="menu-check">{sort === order && <Check size={15} />}</span>
				<span slot="headline">{orders[order]}</span>
			</md-menu-item>)}
		</md-menu>
	</div>;
}
