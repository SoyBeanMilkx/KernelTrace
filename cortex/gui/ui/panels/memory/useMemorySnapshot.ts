import { useEffect, useMemo, useState } from "react";
import { getKtrMemory, getSoMemory } from "../../lib/client";
import { BYTES_PER_ROW, buildMemorySnapshot, memoryPageRows, type MemorySnapshot } from "../../lib/memory";
import { useCallPanels, useMemoryPanel, useSessionPanel } from "../../state/panelContexts";

const empty: MemorySnapshot = { bytes: new Map(), touchedAtStep: new Set(), regionBases: [] };

export function useMemorySnapshot(visible: boolean, selectedStep: number): MemorySnapshot {
	const { workspace, workspaceReady, soRevision, setStatusMessage } = useSessionPanel();
	const { memoryBase: base, memoryRows, memoryImage: image } = useMemoryPanel();
	const { activeTid } = useCallPanels();
	const id = workspace.file?.id;
	const tid = image ? null : activeTid;
	const step = image ? 0 : selectedStep;
	const revision = soRevision;
	const size = memoryPageRows(base, memoryRows) * BYTES_PER_ROW;
	const request = useMemo(() => ({ id, base, size, tid, step, image, revision }),
		[id, base, size, tid, step, image, revision]);
	const [history, setHistory] = useState<{ request: typeof request; snapshot: MemorySnapshot }>();
	useEffect(() => {
		const { id, base, size, tid, step, image } = request;
		if (!visible || !workspaceReady || id === undefined || (!image && tid === null)) return;
		let active = true;
		async function load(fileId: number) {
			const snapshot: MemorySnapshot = { bytes: new Map(), touchedAtStep: new Set(), regionBases: [] };
			if (image) {
				const bytes = await getSoMemory(fileId, base, size);
				if (!active) return;
				bytes.forEach((value, i) => {
					if (value !== null) snapshot.bytes.set(base + BigInt(i), { value, lastStep: null, kind: "static", confidence: "observed" });
				});
			} else if (tid !== null) {
				const { cells, tags } = await getKtrMemory(fileId, tid, step, base, size);
				if (!active) return;
				snapshot.tags = tags;
				for (const cell of cells) {
					const address = base + BigInt(cell.offset);
					snapshot.bytes.set(address, {
						value: cell.value, lastStep: cell.step, kind: cell.kind, confidence: cell.confidence,
						effect: cell.effect, staleSince: cell.stale_since, reason: cell.reason,
					});
					if (cell.step === step && !cell.effect) snapshot.touchedAtStep.add(address);
				}
				if (cells.length) snapshot.regionBases.push(base + BigInt(cells[0].offset));
			}
			setHistory({ request, snapshot });
		}
		void load(id).catch(error => { if (active) setStatusMessage(String(error)); });
		return () => { active = false; };
	}, [visible, workspaceReady, request, setStatusMessage]);

	const demo = useMemo(() => {
		if (!visible || id !== undefined) return empty;
		const segments = workspace.memorySegments;
		return buildMemorySnapshot(image ? segments.filter(s => s.soImage) : segments,
			tid === null ? [] : workspace.stepsByTid[tid] ?? [], step);
	}, [visible, id, image, workspace, tid, step]);
	return history?.request === request ? history.snapshot : demo;
}
