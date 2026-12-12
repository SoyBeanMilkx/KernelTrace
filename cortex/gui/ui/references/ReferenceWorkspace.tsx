import { AnalysisWorkspace } from "../analysis/Workspace";
import { TaintExplorer } from "../taint/TaintExplorer";
import type { Start } from "../taint/useTaintScan";
import { createContext, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { ArrowLeft } from "lucide-react";
import type { PanelId } from "../lib/types";
import type { useTraceStore } from "../state/trace";
import { ReferenceDialog } from "./ReferenceDialog";
import type { Origin } from "./types";

const Open = createContext<((origin: Origin) => void) | null>(null);
export const useOpenReferences = () => useContext(Open);
const Back = createContext<(() => void) | null>(null);

export function ReferenceBackButton() {
	const back = useContext(Back);
	return back && <md-icon-button title="Back to reference origin (Alt+←)" aria-label="Back to reference origin" onClick={back}>
		<ArrowLeft size={16} />
	</md-icon-button>;
}

export function ReferenceWorkspace({ store, reveal, children }: {
	store: ReturnType<typeof useTraceStore>; reveal: (panel: PanelId) => void; children: ReactNode;
}) {
	const [origin, open] = useState<Origin | null>(null);
	const [history, setHistory] = useState<Array<() => void>>([]);
	const [explorers, setExplorers] = useState<{ key: number; panel: PanelId; start: Start }[]>([]);
	const [active, setActive] = useState<number | null>(null);
	const serial = useRef(0);
	const file = store.workspace?.file;
	function visit(panel: PanelId, tid: number, step: number, resume?: () => void) {
		const restore = store.captureLocation();
		setHistory(entries => [...entries, () => { restore(); reveal(panel); resume?.(); }]);
		open(null);
		setActive(null);
		store.visitReference(tid, step);
		reveal("trace");
	}
	function startTaint(forward: boolean, after: boolean) {
		if (!origin) return;
		const register = "register" in origin;
		const tid = register ? origin.tid : store.calls.activeTid;
		if (tid === null) return;
		const start: Start = { forward, after, tid, step: register ? origin.step : store.instruction.selectedStep,
			seed: register ? { kind: "register", register: origin.register, width: origin.width ?? 8 }
				: { kind: "memory", address: origin.address, length: origin.length } };
		launchTaint(start,origin.panel);
	}
	function launchTaint(start: Start, panel: PanelId) {
		const key = ++serial.current;
		setExplorers(items => [...items, { key, panel, start }]);
		open(null);
		setActive(key);
	}
	const last = history.at(-1);
	function back() {
		if (!last) return;
		open(null);
		setHistory(entries => entries.slice(0, -1));
		last();
	}
	useEffect(() => {
		if (!last || origin) return;
		function onKey(e: KeyboardEvent) {
			if (e.altKey && e.key === "ArrowLeft" && !document.querySelector("dialog[open]")) {
				e.preventDefault();
				back();
			}
		}
		window.addEventListener("keydown", onKey);
		return () => window.removeEventListener("keydown", onKey);
	}, [last, origin]);
	return <Open.Provider value={file ? open : null}><Back.Provider value={last ? back : null}>
		<AnalysisWorkspace store={store} jump={(tid,step)=>{store.visitReference(tid,step);reveal("trace");}} taint={s=>launchTaint(s,"trace")}>{children}</AnalysisWorkspace>
		{origin && file && <ReferenceDialog id={file.id} origin={origin} threads={store.workspace!.session.threads}
			onTaint={origin.panel !== "strings" ? startTaint : undefined}
			onClose={() => open(null)} onJump={(tid, step) => visit(origin.panel, tid, step)} />}
		{file && explorers.map(({ key, panel, start }) => <TaintExplorer key={key} id={file.id} start={start} visible={active === key}
			onJump={step => visit(panel, start.tid, step, () => setActive(key))}
			onClose={() => { setExplorers(items => items.filter(item => item.key !== key)); setActive(null); }} />)}
	</Back.Provider></Open.Provider>;
}
