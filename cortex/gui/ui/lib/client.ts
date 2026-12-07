import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { createDemoWorkspace } from "./demo";
import { CallGraph, LoadedWorkspace, MapRegionInfo, TraceSessionInfo, TraceStep } from "./types";

interface WorkspacePayload {
	session: TraceSessionInfo;
	stepsByTid: Record<number, TraceStep[]>;
	callGraphsByTid: Record<number, CallGraph>;
	maps: MapRegionInfo[];
}

export function isTauriRuntime(): boolean {
	return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function loadDemoWorkspace(): LoadedWorkspace {
	return createDemoWorkspace();
}

export async function openKtrFile(): Promise<LoadedWorkspace | null> {
	if (!isTauriRuntime()) {
		return null;
	}
	const selected = await open({
		multiple: false,
		filters: [{ name: "ktrace binary", extensions: ["ktr"] }],
	});
	if (!selected || Array.isArray(selected)) {
		return null;
	}
	const payload = await invoke<WorkspacePayload>("open_ktr_workspace", {
		path: selected,
		mainSo: null,
		startStep: 0,
		maxSteps: 50000,
	});
	return {
		session: payload.session,
		stepsByTid: payload.stepsByTid,
		callGraphsByTid: payload.callGraphsByTid,
		memorySegments: [],
	};
}
