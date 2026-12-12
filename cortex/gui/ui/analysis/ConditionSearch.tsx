import { ListFilterPlus } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { useNotebook } from "./Notebook";
import { ChoiceField } from "../chrome/ChoiceField";
import { FitInput } from "../chrome/FitText";
import { DialogHeader, SurfaceDialog } from "../chrome/SurfaceDialog";
import { REG_NAMES, type CallNode, type LoadedWorkspace } from "../lib/types";
import type { Start } from "../taint/useTaintScan";

export interface RangeSeed { address: string; length: number }
interface Hit { function: string; write: boolean; step: number; pc: string; instruction: string; address: string | null; size: number; value: string | null; call: number }
interface Page { hits: Hit[]; next: number | null }
const accesses = ["any", "read", "write"] as const;
const regModes = ["Off", "Equals before step", "Changed to"] as const;
const memoryModes = ["Off", "Any access", "Read", "Write"] as const;
const valueModes = ["Whole access", "Any matching byte"] as const;
const choices = <T extends string,>(values: readonly T[]) => values.map(value => ({ value, label: value }));
const registers = REG_NAMES.map((label, value) => ({ value, label }));
const digits = (v: string) => /^\d+$/.test(v) && Number.isSafeInteger(Number(v));
function Field({ label, value, set, placeholder }: { label: string; value: string; set: (v: string) => void; placeholder?: string }) {
	return <label className="analysis-field"><span className="field-label">{label}</span><FitInput className="field-control font-mono-code" value={value} placeholder={placeholder} onChange={e => set(e.target.value)} /></label>;
}

export function ConditionSearch({ workspace, initialTid, call, seed, visible, close, jump, taint }: {
	workspace: LoadedWorkspace; initialTid: number; call: CallNode | null; seed?: RangeSeed; visible: boolean;
	close: () => void; jump: (tid: number, step: number) => void; taint: (start: Start) => void;
}) {
	const notebook = useNotebook();
	const [tid, setTid] = useState(initialTid);
	const [scope, setScope] = useState(seed && call?.tid === initialTid ? "Selected call" : "Thread");
	const [from, setFrom] = useState("0"), [through, setThrough] = useState("");
	const [regMode, setRegMode] = useState<typeof regModes[number]>(seed ? "Off" : "Equals before step");
	const [register, setRegister] = useState(0), [regValue, setRegValue] = useState("0x0");
	const [access, setAccess] = useState<typeof memoryModes[number]>(seed ? "Write" : "Off");
	const [address, setAddress] = useState(seed?.address ?? ""), [length, setLength] = useState(String(seed?.length ?? 1));
	const [value, setValue] = useState(""), [valueMode, setValueMode] = useState<typeof valueModes[number]>("Whole access");
	const count = workspace.session.threads.find(t => t.tid === tid)?.step_count ?? 0;
	const query = {
		tid, start: Number(from), end: through ? Number(through) : count - 1, call: scope === "Selected call" && call?.tid === tid ? call.id : null,
		register: regMode === "Off" ? null : { index: register, value: regValue, changed_to: regMode === "Changed to" },
		memory: access === "Off" ? null : { address: address.trim() || null, length: Number(length), access: accesses[memoryModes.indexOf(access) - 1], value: value.trim() || null, byte: valueMode === "Any matching byte" }
	};
	const signature = JSON.stringify(query);
	const [pages, setPages] = useState<Page[]>([]), [page, select] = useState(0), [cursor, setCursor] = useState(0);
	const [busy, setBusy] = useState(false), [error, setError] = useState("");
	const [stopped, setStopped] = useState(false);
	const job = useRef(0);
	function stop() { job.current++; setBusy(false); }
	useEffect(() => {
		stop(); setStopped(false); setPages([]); select(0); setError(""); setCursor(0);
		return () => { job.current++; };
	}, [signature, workspace.file?.id, notebook.aliasKey]);
	useEffect(() => { if (!visible) stop(); }, [visible]);
	async function scan(start: number, reset: boolean) {
		if (!workspace.file) return;
		if (!digits(from) || (through && !digits(through)) || !count || query.end >= count || query.start > query.end) { setError("Choose a valid inclusive step range."); return; }
		if (query.memory?.address && (!digits(length) || !Number(length))) { setError("Enter a positive address range in bytes."); return; }
		const token = ++job.current;
		setBusy(true); setStopped(false); setError("");
		if (reset) { setPages([]); select(0); }
		try {
			for (let at = start; token === job.current;) {
				setCursor(at);
				const result: Page = await invoke("condition_page", { id: workspace.file.id, query, cursor: at, limit: reset ? 1 : 64 });
				if (token !== job.current) return;
				if (result.hits.length || result.next === null) {
					setPages(old => [...old, result]); select(reset ? 0 : pages.length); return;
				}
				at = result.next;
			}
		} catch (e) { if (job.current === token) setError(String(e)); }
		finally { if (job.current === token) setBusy(false); }
	}
	if (!visible) return null;
	const result = pages[page];
	return <SurfaceDialog label="Condition search" className="analysis-dialog" onDismiss={close}>
		<DialogHeader title="Condition search" icon={<ListFilterPlus size={21} aria-hidden="true" />} onClose={close} />
		<div className="analysis-body">
			<div className="analysis-grid">
				<ChoiceField label="Thread" value={tid} options={workspace.session.threads.map(t => ({ value: t.tid, label: `T${t.tid}` }))} onChange={t => { setTid(t); setScope("Thread"); }} />
				<ChoiceField label="Scope" value={scope} options={choices(call?.tid === tid ? ["Thread", "Selected call"] : ["Thread"])} onChange={setScope} />
				<Field label="From step" value={from} set={setFrom} /><Field label="Through step" value={through} set={setThrough} placeholder={String(count - 1)} />
			</div>
			{scope === "Selected call" && call && <small>{notebook.name(call)} · call #{call.id} · #{call.start_step}–#{call.end_step}</small>}
			<div className="analysis-grid">
				<ChoiceField label="Register condition" value={regMode} options={choices(regModes)} onChange={setRegMode} />
				{regMode !== "Off" && <><ChoiceField label="Register" value={register} options={registers} onChange={setRegister} /><Field label="Register value · hex" value={regValue} set={setRegValue} /></>}
			</div>
			<div className="analysis-grid">
				<ChoiceField label="Memory condition" value={access} options={choices(memoryModes)} onChange={setAccess} />
				{access !== "Off" && <><Field label="Address · hex" value={address} set={setAddress} placeholder="Any address" />{address && <Field label="Range · bytes" value={length} set={setLength} />}
					<Field label="Access value · hex" value={value} set={setValue} placeholder="Any value" />{value && <ChoiceField label="Match value" value={valueMode} options={choices(valueModes)} onChange={setValueMode} />}</>}
			</div>
			<div className="analysis-actions"><md-filled-button disabled={busy || (!query.register && !query.memory)} onClick={() => void scan(query.start, true)}>Find first match</md-filled-button>
				{busy && <><span role="status">Scanning from #{cursor.toLocaleString()}</span><md-text-button onClick={() => { stop(); setStopped(true); }}>Stop</md-text-button></>}
				{stopped && !busy && <><span role="status">Stopped at #{cursor.toLocaleString()}</span><md-text-button onClick={() => void scan(cursor, !pages.length)}>Resume</md-text-button></>}
				{error && <span role="alert">{error}</span>}</div>
			{result && <><div className="analysis-results">{result.hits.map(hit => <div className="analysis-hit" key={hit.step}>
				<button onClick={() => jump(tid, hit.step)}><strong>#{hit.step.toLocaleString()}</strong> {hit.instruction}<small>{hit.function} · {hit.pc}{hit.address && ` · ${hit.address} · ${hit.value}`}</small></button>
				<button className="text-action" onClick={() => taint({
					tid, step: hit.step, forward: false, after: hit.address ? hit.write : query.register!.changed_to,
					seed: hit.address ? { kind: "memory", address: hit.address, length: hit.size } : { kind: "register", register, width: 8 }
				})}>Backward taint</button>
			</div>)}</div>{!result.hits.length && <p role="status">No further matches in this range.</p>}
				<div className="analysis-actions"><md-text-button disabled={busy || !page} onClick={() => select(page - 1)}>Previous</md-text-button>
					<md-text-button disabled={busy || result.next === null} onClick={() => page + 1 < pages.length ? select(page + 1) : void scan(result.next!, false)}>Next matches</md-text-button></div></>}
		</div>
	</SurfaceDialog>;
}
