import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { chooseIndexDirectory, chooseSymbolLibraries, chooseTracePath, closeKtrFile, isTauriRuntime, openTraceFile } from "../lib/client";
import { type LoadedWorkspace, type LoadPhase } from "../lib/types";
import { useArchive } from "./useArchive";
import { useIndexStatus } from "./fileIndex";

export function useWorkspaceFiles(resetSelection: (workspace: LoadedWorkspace | null) => void, report: (message: string | null) => void) {
	const [primary, setPrimary] = useState<LoadedWorkspace | null>(null);
	const [alternate, setAlternate] = useState<LoadedWorkspace | null>(null);
	const source = alternate ?? primary;
	const archive = useArchive(report);
	const libraries = useRef<string[]>([]);
	const [loadingSymbols, setLoadingSymbols] = useState("");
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
			},
		};
	}, [source, index]);
	const fileReady = Boolean(index?.done && !index.error);
	const phase: LoadPhase = index?.phase ?? (/\.atr$/i.test(path) ? "restoring" : "parsing");
	const loadProgress = loadingSymbols
		? { phase: "symbols" as const, name: loadingSymbols, read: 0, total: 0 }
		: source?.file && !index?.done
			? { phase, name: path.split(/[\\/]/).pop() ?? "", read: index?.indexed_bytes ?? 0, total: source.session.file_bytes }
			: null;

	const showWorkspace = useCallback((loaded: LoadedWorkspace | null) => {
		setOpenError(null);
		setPrimary(loaded);
		setAlternate(null);
		resetSelection(loaded);
	}, [resetSelection]);

	const handleOpenFile = useCallback(async (changeDirectory = false, withSymbols = false) => {
		if (!isTauriRuntime()) {
			report("请在 Tauri 桌面窗口中打开 .ktr 或 .atr 文件");
			return;
		}
		if (openRequest.current || archive.busy()) {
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
			if (!changeDirectory) {
				const selected = withSymbols ? await chooseSymbolLibraries() : [];
				if (!selected || request.cancelled) return;
				libraries.current = selected;
			}
			if (libraries.current.length) {
				setOpenError(null);
				setLoadingSymbols(libraries.current.map(file => file.split(/[\\/]/).pop()).join(", "));
			}
			report(libraries.current.length ? "正在加载 SO 符号…" : "正在打开 trace 文件…");
			const loaded = await openTraceFile(nextPath, tempDir, undefined, libraries.current);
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
			setLoadingSymbols("");
			openRequest.current = null;
		}
	}, [showWorkspace, path, openError, report, archive.busy]);

	const canSaveAnalysis = !!file && fileReady && !archive.dialog.target;
	function handleSaveAnalysis() {
		if (canSaveAnalysis && !openRequest.current && !archive.busy()) {
			void archive.save({ id: file.id, path });
		}
	}

	const cancelLoad = () => {
		if (archive.busy()) return;
		if (openRequest.current) {
			openRequest.current.cancelled = true;
		}
		if (primary?.file) {
			void closeKtrFile(primary.file.id).catch((err) => report(String(err)));
		}
		showWorkspace(null);
		report(null);
	};

	const loadError = openError ?? (index?.error ? { path, message: index.error } : null);
	const dismissLoadError = () => {
		if (index?.error) cancelLoad();
		else {
			setOpenError(null);
			report(null);
		}
	};

	useEffect(() => {
		if (index?.error) {
			report(index.error);
		} else if (index?.done) {
			report(`${index.phase === "restoring" ? "已从 ATR 载入" : "已解析 KTR"} ${(workspace?.session.loaded_steps ?? 0).toLocaleString()} 步 · ${workspace?.session.capture?.integrity ?? "unknown"} · ${path}`);
		}
	}, [index?.done, index?.error, index?.phase, workspace?.session.loaded_steps, path, report]);

	return {
		primary, selectDiffFile: (loaded: LoadedWorkspace) => {
			if (source?.file?.id !== loaded.file?.id) {
				setAlternate(loaded.file?.id === primary?.file?.id ? null : loaded);
				resetSelection(loaded);
			}
		},
		workspace, workspaceReady: fileReady, clocks: index?.clocks, loadProgress,
		loadError, dismissLoadError, handleOpenFile, handleSaveAnalysis, canSaveAnalysis, archiveDialog: archive.dialog,
		cancelLoad,
	};
}
