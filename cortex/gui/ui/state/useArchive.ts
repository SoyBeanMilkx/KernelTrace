import { getCurrentWindow } from "@tauri-apps/api/window";
import { useCallback, useEffect, useEffectEvent, useRef, useState } from "react";
import { chooseAnalysisPath, isTauriRuntime, saveAnalysis } from "../lib/client";
import { invoke } from "../lib/invoke";

interface ArchiveTarget {
	id: number;
	path: string;
}

export function useArchive(report: (message: string) => void) {
	const [pending, setPending] = useState<ArchiveTarget[]>([]);
	const [saving, setSaving] = useState<ArchiveTarget>();
	const [error, setError] = useState("");
	const writing = useRef<Promise<boolean> | null>(null);
	const closing = useRef(false);
	const busy = useCallback(() => closing.current || !!writing.current, []);

	async function write(target: ArchiveTarget) {
		setError("");
		try {
			const destination = await chooseAnalysisPath(target.path);
			if (!destination) return false;
			setSaving(target);
			report(`正在保存 ${destination}`);
			await saveAnalysis(target.id, destination);
			report(`已保存 ${destination}`);
			return true;
		} catch (err) {
			setError(`保存失败 · ${err}`);
			report(String(err));
			return false;
		} finally {
			setSaving(undefined);
			writing.current = null;
		}
	}

	function save(target: ArchiveTarget) {
		if (writing.current) return false;
		writing.current = write(target);
		return writing.current;
	}

	async function advance(remaining: ArchiveTarget[]) {
		if (remaining.length) {
			setError("");
			setPending(remaining);
			return;
		}
		try {
			await getCurrentWindow().destroy();
		} catch (err) {
			closing.current = false;
			setError(`无法关闭窗口 · ${err}`);
			report(String(err));
		}
	}

	const close = useEffectEvent(async () => {
		if (closing.current) return;
		closing.current = true;
		try {
			if (writing.current && !(await writing.current)) {
				closing.current = false;
				return;
			}
			await advance(await invoke<ArchiveTarget[]>("pending_archives"));
		} catch (err) {
			closing.current = false;
			report(String(err));
		}
	});

	useEffect(() => {
		if (!isTauriRuntime()) return;
		const listener = getCurrentWindow().onCloseRequested(event => {
			event.preventDefault();
			void close();
		});
		void listener.catch(err => report(String(err)));
		return () => { void listener.then(unlisten => unlisten(), () => {}); };
	}, [report]);

	function cancel() {
		if (writing.current) return;
		closing.current = false;
		setPending([]);
	}

	async function confirm(action: "save" | "discard") {
		if (!pending.length || writing.current) return;
		if (action === "save" && !(await save(pending[0]))) return;
		await advance(pending.slice(1));
	}

	return {
		save,
		busy,
		dialog: { target: saving ?? pending[0], remaining: pending.length, saving: !!saving, error, cancel, confirm },
	};
}
