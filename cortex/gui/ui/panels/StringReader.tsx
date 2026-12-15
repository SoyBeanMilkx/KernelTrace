import { Confidence } from "../chrome/Confidence";
import { useOpenReferences } from "../references/ReferenceWorkspace";
import { SurfaceDialog } from "../chrome/SurfaceDialog";
import { CaseSensitive, ChevronLeft, ChevronRight, Copy, LocateFixed, Maximize2, X } from "lucide-react";
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { SelectableAction } from "../workbench/SelectableAction";
import { TraceString } from "../lib/types";
import { useSessionPanel } from "../state/panelContexts";

const utf8 = new TextEncoder();

function snippetTail(text: string, start: number) {
	const end = start + 512;
	return end < text.length ? text.slice(start, end).replace(/[\uD800-\uDBFF]$/, "") + "…" : text.slice(start);
}

export function StringSnippet({ text, query }: { text: string; query: string }) {
	const at = query ? text.indexOf(query) : -1;
	if (at < 0) return <>{snippetTail(text, 0)}</>;
	let start = Math.max(0, at - 12);
	if (text.charCodeAt(start) >= 0xdc00 && text.charCodeAt(start) <= 0xdfff) start--;
	return <>{start > 0 && "…"}{text.slice(start, at)}<mark>{query}</mark>{snippetTail(text, at + query.length)}</>;
}

interface ReaderProps {
	row: TraceString;
	query: string;
	onClose: () => void;
}

export function StringReader({ row, query, onClose }: ReaderProps) {
	const openReferences = useOpenReferences();
	const { inspectString, workspace } = useSessionPanel();
	const [occurrence, setOccurrence] = useState(0);
	const [viewer, setViewer] = useState<"closed" | "open" | "closing">("closed");
	const expanded = viewer !== "closed";
	const [copyStatus, setCopyStatus] = useState("");
	const expandButton = useRef<HTMLButtonElement>(null);
	const restoreFocus = useRef(false);
	const body = useRef<HTMLPreElement>(null);
	const mark = useRef<HTMLElement>(null);
	const matches = useMemo(() => {
		const positions: number[] = [];
		if (query) {
			for (let at = row.text.indexOf(query); at >= 0; at = row.text.indexOf(query, at + query.length)) {
				positions.push(at);
			}
		}
		return positions;
	}, [row.text, query]);
	const at = matches[occurrence] ?? -1;
	const byteLength = useMemo(() => utf8.encode(row.text).length, [row.text]);
	useLayoutEffect(() => {
		const frame = requestAnimationFrame(() => {
			if (!expanded && restoreFocus.current) {
				restoreFocus.current = false;
				expandButton.current?.focus({ preventScroll: true });
			}
			const pane = body.current;
			const hit = mark.current;
			if (pane && hit) {
				const first = hit.getClientRects()[0];
				if (first) pane.scrollTop += first.top - pane.getBoundingClientRect().top - (pane.clientHeight - first.height) / 2;
			}
		});
		return () => cancelAnimationFrame(frame);
	}, [at, expanded]);

	function showMemory(fullString: boolean) {
		if (expanded) setViewer("closing");
		if (fullString || at < 0) inspectString(row, 0, byteLength);
		else inspectString(row, utf8.encode(row.text.slice(0, at)).length, utf8.encode(query).length);
	}

	async function copy() {
		try {
			await navigator.clipboard.writeText(row.text);
			setCopyStatus("Copied");
		} catch {
			const pane = body.current;
			if (!pane) return;
			pane.focus();
			pane.ownerDocument.getSelection()?.selectAllChildren(pane);
			setCopyStatus(pane.ownerDocument.execCommand("copy") ? "Copied" : "Press ⌘C / Ctrl+C");
		}
	}

	function closeExpanded() {
		restoreFocus.current = true;
		setViewer("closing");
	}

	const content = <>
		<header className="reader-head">
			{expanded && <h2 className="reader-title"><CaseSensitive size={20} aria-hidden="true" />String viewer</h2>}
			<div className="reader-meta">
				<SelectableAction title="Show full string in Memory" className="reader-address" onClick={() => showMemory(true)}>{row.address}</SelectableAction>
				{row.step === null ? <span>{workspace.session.module_name}+{row.offset}</span>
					: <><span>First #{row.step.toLocaleString()}</span><span>T{row.tid}</span>{row.invocation_id != null && <span>Invocation #{row.invocation_id}</span>}</>}<span>{byteLength.toLocaleString()} B</span>
				{row.history && <><Confidence level={row.history.confidence} />
					<span>{row.history.occurrences.toLocaleString()} {row.history.occurrences === 1 ? "occurrence" : "occurrences"} in invocation</span>
					<span>Latest #{row.history.last_step.toLocaleString()} · {row.history.until === null ? "through segment end" : "until #" + row.history.until.toLocaleString() + " (exclusive)"}</span></>}
			</div>
			<div className="string-toolbar flex flex-wrap items-center gap-0.5">
				{matches.length > 1 && <>
					<button aria-label="Previous match" onClick={() => setOccurrence(i => (i + matches.length - 1) % matches.length)}><ChevronLeft /></button>
					<span className="tabular-nums" aria-live="polite">{occurrence + 1}/{matches.length}</span>
					<button aria-label="Next match" onClick={() => setOccurrence(i => (i + 1) % matches.length)}><ChevronRight /></button>
				</>}
				{openReferences && <button title="Find references to these string bytes" onClick={() => {
					if (expanded) setViewer("closing");
					openReferences({ panel: "strings", address: row.address, length: byteLength });
				}}>Xrefs</button>}
				<button title="Copy full string" onClick={copy}><Copy />{copyStatus || "Copy"}</button>
				<button title={at < 0 ? "Show string in Memory" : "Show current match in Memory"} onClick={() => showMemory(false)}><LocateFixed />Memory</button>
				{!expanded && <button ref={expandButton} title="Expand full string" aria-label="Expand full string" onClick={() => setViewer("open")}><Maximize2 /></button>}
				<button aria-label={expanded ? "Close expanded view" : "Close string preview"} title={expanded ? "Close expanded view (Esc)" : "Close string preview"}
					onClick={expanded ? closeExpanded : onClose}><X /></button>
			</div>
		</header>
		<pre tabIndex={0} aria-label="Full string" ref={body} className="reader-text m-0 min-h-0 flex-1 cursor-text overflow-auto overscroll-contain whitespace-pre-wrap px-3 py-2 font-mono-code text-code leading-relaxed wrap-anywhere select-text"
			onKeyDown={e => {
				if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "a") {
					e.preventDefault();
					e.currentTarget.ownerDocument.getSelection()?.selectAllChildren(e.currentTarget);
				}
			}}>
			{at < 0 ? row.text : <>{row.text.slice(0, at)}<mark ref={mark}>{query}</mark>{row.text.slice(at + query.length)}</>}
		</pre>
	</>;
	return <aside className="reader-pane flex min-h-0 min-w-0 basis-[57%] flex-col border-t bg-panel @min-[600px]:border-t-0 @min-[600px]:border-l" aria-label="String preview">
		{!expanded && content}
		{viewer === "open" && <SurfaceDialog onExited={() => setViewer("closed")} label="Full string viewer" className="reader-dialog" initialFocus={body} onDismiss={closeExpanded}>
			<div className="flex h-full flex-col">{content}</div>
		</SurfaceDialog>}
	</aside>;
}
