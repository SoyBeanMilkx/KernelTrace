import { Spinner } from "../chrome/Progress";
import { FileOutput } from "lucide-react";
import { ChoiceField } from "../chrome/ChoiceField";
import { FitInput } from "../chrome/FitText";
import { Channel, invoke } from "../lib/invoke";
import { save } from "@tauri-apps/plugin-dialog";
import { createContext, useContext, useEffect, useRef, useState } from "react";
import { DialogHeader, SurfaceDialog } from "../chrome/SurfaceDialog";
import { REG_NAMES } from "../lib/types";
import type { Counts, Seed, Start, Stop } from "./useTaintScan";

export const OpenSlice = createContext<((start: Start) => void) | null>(null);
export const useOpenSlice = () => useContext(OpenSlice);
interface Progress { scanned: number; nodes: number }
interface Summary extends Progress { stop: Stop; dependencies: Counts }
const directions = [{ value: false, label: "Backward" }, { value: true, label: "Forward" }];
const criteria = [{ value: "register", label: "Register" }, { value: "memory", label: "Memory" }] as const;
const moments = [{ value: false, label: "Before step" }, { value: true, label: "After step" }];
const registers = REG_NAMES.map((label, value) => ({ value, label }));
const widths = [{ value: 8, label: "64 bits" }, { value: 4, label: "32 bits" }];
let sequence = Date.now() * 16;

export function SliceDialog({ id, start, steps, onClose, onSaved }: {
	id: number; start: Start; steps: number; onClose: () => void; onSaved: (message: string) => void;
}) {
	const [step, setStep] = useState(String(start.step));
	const [kind, setKind] = useState(start.seed.kind);
	const [register, setRegister] = useState(start.seed.kind === "register" ? start.seed.register : 0);
	const [width, setWidth] = useState(start.seed.kind === "register" ? start.seed.width : 8);
	const [address, setAddress] = useState(start.seed.kind === "memory" ? start.seed.address : "");
	const [length, setLength] = useState(start.seed.kind === "memory" ? String(start.seed.length) : "1");
	const [forward, setForward] = useState(start.forward);
	const [after, setAfter] = useState(start.after);
	const [progress, setProgress] = useState<Progress | null>(null);
	const [error, setError] = useState("");
	const token = useRef<number | null>(null);
	useEffect(() => () => {
		if (token.current !== null) {
			void invoke("cancel_slice_export", { token: token.current }).catch(() => {});
			token.current = null;
		}
	}, []);
	async function write() {
		if (token.current !== null) return;
		const origin = Number(step), bytes = Number(length);
		if (!/^\d+$/.test(step) || !Number.isSafeInteger(origin) || origin >= steps) {
			setError("Choose a recorded step in this thread."); return;
		}
		if (kind === "memory" && (!/^(?:0x)?[\da-f]{1,16}$/i.test(address.trim()) || !Number.isInteger(bytes) || bytes < 1 || bytes > 65536)) {
			setError("Enter a hexadecimal address and a length of 1–65,536 bytes."); return;
		}
		const seed: Seed = kind === "register" ? { kind, register, width: register === 32 ? 8 : width } :
			{ kind, address: "0x" + address.trim().toLowerCase().replace(/^0x/, ""), length: bytes };
		const job = sequence += 2;
		token.current = job;
		setError(""); setProgress({ scanned: 0, nodes: 0 });
		try {
			const path = await save({ title: "Export dynamic data slice", defaultPath: `slice-T${start.tid}-${origin}.json`,
				filters: [{ name: "Dynamic data slice", extensions: ["json"] }] });
			if (!path || token.current !== job) return;
			const channel = new Channel<Progress>(p => { if (token.current === job) setProgress(p); });
			const result = await invoke<Summary>("export_slice", { id, token: job, path,
				request: { tid: start.tid, step: origin, forward, after, seed }, progress: channel });
			if (token.current !== job) return;
			token.current = null;
			onSaved(`Exported ${result.nodes.toLocaleString()} nodes · ${result.dependencies.edges.toLocaleString()} edges · ${result.stop.complete ? "Complete" : "Interrupted"} · ${result.stop.reason} · ${path}`);
			onClose();
		} catch (e) {
			if (token.current === job) setError(String(e));
		} finally {
			if (token.current === job) { token.current = null; setProgress(null); }
		}
	}
	return <SurfaceDialog label="Export dynamic data slice" className="slice-dialog" onDismiss={onClose}>
		<DialogHeader title="Export dynamic data slice" icon={<FileOutput size={21} />} onClose={onClose}/>
		<form onSubmit={e => { e.preventDefault(); void write(); }}>
			<fieldset disabled={!!progress}>
				<label><span className="field-label">Trace step · T{start.tid}</span><FitInput className="field-control font-mono-code" value={step} inputMode="numeric" onChange={e => setStep(e.target.value)}/></label>
				<ChoiceField label="Direction" value={forward} options={directions} onChange={setForward} />
				<ChoiceField label="Criterion" value={kind} options={criteria} onChange={setKind} />
				<ChoiceField label="Value at" value={after} options={moments} onChange={setAfter} />
				{kind === "register" ? <>
					<ChoiceField label="Register" value={register} options={registers} onChange={setRegister} />
					{register !== 32 && <ChoiceField label="Width" value={width} options={widths} onChange={setWidth} />}
				</> : <>
					<label><span className="field-label">Address</span><FitInput className="field-control font-mono-code" value={address} placeholder="0x…" onChange={e => setAddress(e.target.value)}/></label>
					<label><span className="field-label">Bytes</span><FitInput className="field-control font-mono-code" inputMode="numeric" value={length} onChange={e => setLength(e.target.value)}/></label>
				</>}
			</fieldset>
			<p className="text-muted">Exports the recorded value dependencies and their linked steps up to the scan boundary.</p>
			{error && <p role="alert" className="text-error">{error}</p>}
			{progress && <p role="status"><Spinner/>{progress.scanned.toLocaleString()} scanned · {progress.nodes.toLocaleString()} slice nodes</p>}
			<footer><md-text-button type="button" onClick={onClose}>Cancel</md-text-button>
				<button className="slice-export" type="submit" disabled={!!progress}>Export JSON…</button></footer>
		</form>
	</SurfaceDialog>;
}
