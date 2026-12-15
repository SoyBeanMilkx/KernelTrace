import { Spinner } from "../chrome/Progress";
import { invoke } from "../lib/invoke";
import { save } from "@tauri-apps/plugin-dialog";
import { ChevronLeft, ChevronRight, Download } from "lucide-react";
import { useEffect, useState } from "react";
import { useNotebook } from "../analysis/Notebook";
import { useSessionPanel } from "../state/panelContexts";
import { useReports } from "./Workspace";

export const fmt = (v: number) => v.toLocaleString(undefined, { maximumFractionDigits: 2 });
export function useReport<T>(request: object, visible: boolean): { data?: T; error?: string } {
	const { id, checked } = useReports();
	const { aliasKey } = useNotebook();
	const scan = "kind" in request && (request.kind === "timeline" || request.kind === "diagnostics");
	const key = JSON.stringify([id, request, scan && "tid" in request ? checked[Number(request.tid)] : aliasKey]);
	const [response, setResponse] = useState<{ key: string; data?: T; error?: string }>();
	useEffect(() => {
		if (!visible || id === undefined || response?.key === key) return;
		let active = true;
		const timer = setTimeout(() => {
			void invoke<T>("analysis_report", { id, request }).then(
				(data) => {
					if (active) setResponse({ key, data });
				},
				(e) => {
					if (active) setResponse({ key, error: String(e) });
				}
			);
		}, 45);
		return () => {
			active = false;
			clearTimeout(timer);
		};
	}, [key, visible]);
	return response?.key === key ? response : {};
}

export function Pending({ error }: { error?: string }) {
	return (
		<p role={error ? "alert" : "status"} className="report-message">
			{error ?? <><Spinner/>Calculating…</>}
		</p>
	);
}

export function Pager({ count, offset, change }: { count: number; offset: number; change: (n: number) => void }) {
	return (
		<span className="report-pager">
			<button className="text-action" disabled={!offset} onClick={() => change(offset - 100)} title="Previous page">
				<ChevronLeft size={15} />
			</button>
			{fmt(count ? offset + 1 : 0)}–{fmt(Math.min(count, offset + 100))} / {fmt(count)}
			<button className="text-action" disabled={offset + 100 >= count} onClick={() => change(offset + 100)} title="Next page">
				<ChevronRight size={15} />
			</button>
		</span>
	);
}

function field(value: unknown) {
	const text = typeof value === "string" && /^[=+@\-\t\r]/.test(value) ? "'" + value : String(value ?? "");
	return '"' + text.replaceAll('"', '""') + '"';
}

export function Export({ rows, name }: { rows: object[]; name: string }) {
	const { setStatusMessage } = useSessionPanel();
	const [saving, setSaving] = useState(false);
	async function write(ext: "csv" | "json") {
		if (saving) return;
		setSaving(true);
		try {
			const path = await save({ defaultPath: name + "." + ext, filters: [{ name: ext.toUpperCase(), extensions: [ext] }] });
			if (!path) return;
			if (!path.toLowerCase().endsWith("." + ext)) throw new Error("Choose a ." + ext + " destination.");
			const keys = Object.keys(rows[0]);
			const content =
				ext === "json"
					? JSON.stringify(rows, null, 2)
					: "\ufeff" +
						[keys.map(field).join(","), ...rows.map((row) => keys.map((k) => field(Reflect.get(row, k))).join(","))].join(
							"\r\n"
						);
			await invoke("export_report", { path, content });
			setStatusMessage("Saved " + path);
		} catch (e) {
			setStatusMessage(String(e));
		} finally {
			setSaving(false);
		}
	}
	return (
		<span className="report-export">
			{saving ? <Spinner/> : <Download size={14} />}
			{(["csv", "json"] as const).map((ext) => (
				<button key={ext} className="text-action" disabled={saving || !rows.length} onClick={() => void write(ext)}>
					{ext.toUpperCase()}
				</button>
			))}
		</span>
	);
}
