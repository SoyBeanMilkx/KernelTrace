import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { chooseAnalysisPath, chooseIndexDirectory, chooseTracePath, closeKtrFile, isTauriRuntime, loadDemoWorkspace, openTraceFile, saveAnalysis } from "../lib/client";
import { type LoadedWorkspace, type LoadPhase } from "../lib/types";
import { useIndexStatus } from "./fileIndex";

export function useWorkspaceFiles(resetSelection: (workspace: LoadedWorkspace | null) => void, report: (message: string | null) => void) {
	const [primary, setPrimary] = useState<LoadedWorkspace | null>(null);
	const [alternate, setAlternate] = useState<LoadedWorkspace | null>(null);
	const source = alternate ?? primary;
	const saveRequest = useRef(false);
	const [saving, setSaving] = useState(false);
	const openRequest = useRef<{ cancelled: boolean } | null>(null);

	const [openError, setOpenError] = useState<{ path: string; message: string } | null>(null);
	const file = source?.file;
	const path = source?.session.path ?? "";
	const index = useIndexStatus(file?.id, report);
	const workspace = useMemo(() => {
		if (!source || !index) {
			return source;
		}
		const loaded = index.threads.reduce((total, thread) => total + thread.step_count, 0);
		return {
			...source,
			session: {
				...source.session,
				threads: index.threads,
				loaded_steps: loaded,
				total_steps: index.done && !index.error ? loaded : Math.max(loaded, source.session.total_steps),
			},
		};
	}, [source, index]);
	const fileReady = Boolean(index?.done && !index.error);
	const phase: LoadPhase = index?.phase ?? (/\.atr$/i.test(path) ? "restoring" : "parsing");
	const loadProgress = source?.file && !index?.done
		? { phase, read: index?.indexed_bytes ?? 0, total: source.session.file_bytes }
		: null;

	const showWorkspace = useCallback((loaded: LoadedWorkspace | null) => {
		setOpenError(null);
		setPrimary(loaded);
		setAlternate(null);
		resetSelection(loaded);
	}, [resetSelection]);

	const handleOpenFile = useCallback(async (changeDirectory = false) => {
		if (!isTauriRuntime()) {
			report("请在 Tauri 桌面窗口中打开 .ktr 或 .atr 文件");
			return;
		}
		if (openRequest.current || saveRequest.current) {
			return;
		}
		const request = { cancelled: false };
		openRequest.current = request;
		let nextPath = changeDirectory ? (openError?.path || path) : "";
		try {
			let tempDir: string | undefined;
			if (changeDirectory) {
				const dir = await chooseIndexDirectory();
				if (typeof dir !== "string") return;
				tempDir = dir;
			} else {
				nextPath = await chooseTracePath() ?? "";
			}
			if (!nextPath || request.cancelled) return;
			report("正在打开 trace 文件…");
			const loaded = await openTraceFile(nextPath, tempDir);
			if (request.cancelled) {
				if (loaded.file) await closeKtrFile(loaded.file.id);
			} else {
				showWorkspace(loaded);
				report(null);
			}
		} catch (err) {
			if (!request.cancelled) {
				setOpenError({ path: nextPath, message: String(err) });
				report(String(err));
			}
		} finally {
			openRequest.current = null;
		}
	}, [showWorkspace, path, openError, report]);

	const canSaveAnalysis = Boolean(file && index?.done && !index.error && !saving);
	const handleSaveAnalysis = useCallback(async () => {
		if (!canSaveAnalysis || !file || saveRequest.current || openRequest.current) return;
		saveRequest.current = true;
		setSaving(true);
		try {
			const destination = await chooseAnalysisPath(path);
			if (!destination) return;
			report(`正在保存 ${destination}`);
			await saveAnalysis(file.id, destination);
			report(`已保存 ${destination}`);
		} catch (err) {
			report(String(err));
		} finally {
			saveRequest.current = false;
			setSaving(false);
		}
	}, [canSaveAnalysis, file, path, report]);

	const leaveFile = (next: LoadedWorkspace | null) => {
		if (saveRequest.current) return;
		if (openRequest.current) {
			openRequest.current.cancelled = true;
		}
		if (primary?.file) {
			void closeKtrFile(primary.file.id).catch((err) => report(String(err)));
		}
		showWorkspace(next);
		report(null);
	};

	const loadError = openError ?? (index?.error ? { path, message: index.error } : null);
	const dismissLoadError = () => {
		if (index?.error) leaveFile(null);
		else {
			setOpenError(null);
			report(null);
		}
	};

	useEffect(() => {
		if (index?.error) {
			report(index.error);
		} else if (index?.done) {
			report(`${index.phase === "restoring" ? "已从 ATR 载入" : "已解析 KTR"} ${(workspace?.session.loaded_steps ?? 0).toLocaleString()} 步 · ${path}`);
		}
	}, [index?.done, index?.error, index?.phase, workspace?.session.loaded_steps, path, report]);

	return {
		primary, selectDiffFile: (loaded: LoadedWorkspace) => {
			if (source?.file?.id !== loaded.file?.id) {
				setAlternate(loaded.file?.id === primary?.file?.id ? null : loaded);
				resetSelection(loaded);
			}
		},
		workspace, workspaceReady: !!workspace && (!file || fileReady), loadProgress,
		loadError, dismissLoadError, handleOpenFile, handleSaveAnalysis, canSaveAnalysis,
		handleLoadDemo: () => leaveFile(loadDemoWorkspace()), cancelLoad: () => leaveFile(null),
	};
}
