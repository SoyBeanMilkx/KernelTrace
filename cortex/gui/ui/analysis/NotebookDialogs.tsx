import { Spinner } from "../chrome/Progress";
import { ArrowRight, Bookmark, MessageSquare, PencilLine } from "lucide-react";
import { useRef, useState } from "react";
import { DialogHeader, SurfaceDialog } from "../chrome/SurfaceDialog";
import { FitInput } from "../chrome/FitText";
import { keyboardContextMenu, useContextMenu } from "../chrome/ContextMenu";
import type { Mark } from "./Notebook";

export function AnnotationEditor({ kind, target, initial, original, save, close }: {
	kind: "name" | "note"; target: string; initial: string; original?: string;
	save: (value: string) => Promise<void>; close: () => void;
}) {
	const [draft, setDraft] = useState(initial);
	const [busy, setBusy] = useState(false);
	const [error, setError] = useState("");
	const field = useRef<HTMLInputElement | HTMLTextAreaElement | null>(null);
	const rename = kind === "name";
	const title = rename ? "Rename function" : "Step note";
	const value = rename ? draft.trim() : draft;
	async function submit() {
		if (busy || initial === value) return;
		setBusy(true);
		try { await save(value); close(); }
		catch (e) { setError(String(e)); setBusy(false); }
	}
	const dismiss = () => { if (!busy) close(); };
	return <SurfaceDialog label={title} className="annotation-editor" initialFocus={field} onDismiss={dismiss}>
		<DialogHeader title={title} icon={rename ? <PencilLine size={21} /> : <MessageSquare size={21} />} onClose={dismiss}/>
		<form onSubmit={e => { e.preventDefault(); void submit(); }}>
			<div className="annotation-fields"><p className="annotation-target">{target}</p>
				{rename ? <FitInput ref={el => { field.current = el; }} aria-label="Function name" className="field-control"
					value={draft} placeholder={original} onFocus={e => e.target.select()} onChange={e => setDraft(e.target.value)}/>
					: <textarea ref={el => { field.current = el; }} aria-label="Step note" className="notebook-note"
						value={draft} rows={4} onChange={e => setDraft(e.target.value)}
						onKeyDown={e => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); void submit(); } }}/>}
				{error && <p role="alert">{error}</p>}
			</div>
			<footer className="annotation-footer"><md-text-button type="button" disabled={busy} onClick={dismiss}>Cancel</md-text-button>
				<md-filled-button type="submit" disabled={busy || initial === value}>{busy && <Spinner/>}{rename ? "Rename" : "Save"}</md-filled-button></footer>
		</form>
	</SurfaceDialog>;
}

export function MarksDialog({ marks, jump, edit, toggle, close }: {
	marks: Mark[]; jump: (mark: Mark) => void; edit: (mark: Mark) => void; toggle: (mark: Mark) => void; close: () => void;
}) {
	const menu = useContextMenu();
	return <SurfaceDialog label="Bookmarks and notes" className="marks-dialog" onDismiss={close}>
		<DialogHeader title="Bookmarks and notes" icon={<Bookmark size={21} />} onClose={close}/>
		{marks.length ? <div className="marks-list">{marks.map(mark => {
			const Icon = mark.bookmark ? Bookmark : MessageSquare;
			return <button type="button" key={mark.tid + "/" + mark.step} aria-haspopup="menu" onClick={() => jump(mark)}
				onKeyDown={keyboardContextMenu} onContextMenu={e => menu(e, [
					{ icon: ArrowRight, label: "Go to step", run: () => jump(mark) },
					{ icon: MessageSquare, label: mark.note ? "Edit note…" : "Add note…", run: () => edit(mark) },
					{ icon: Bookmark, label: mark.bookmark ? "Remove bookmark" : "Add bookmark", run: () => toggle(mark) },
				])}>
				<Icon size={15}/><span><strong>#{mark.step.toLocaleString()}</strong> · T{mark.tid} · call #{mark.call}
					{mark.note && <small>{mark.note}</small>}</span>
			</button>;
		})}</div> : <p className="marks-empty">Right-click a trace step to add a bookmark or note.</p>}
	</SurfaceDialog>;
}
