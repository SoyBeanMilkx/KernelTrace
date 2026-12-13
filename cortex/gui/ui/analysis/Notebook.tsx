import { invoke } from "@tauri-apps/api/core";
import { createContext, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { CallNode } from "../lib/types";
import type { useTraceStore } from "../state/trace";
import { AnnotationEditor, MarksDialog } from "./NotebookDialogs";

export interface Place { tid: number; step: number; call: number }
export interface Mark extends Place { bookmark: boolean; note: string }
interface Alias { module: string; address: string; relative: boolean; name: string }
interface Book { revision: number; marks: Mark[]; aliases: Alias[] }
type Edit = { kind: "mark"; tid: number; step: number; bookmark: boolean; note: string } | { kind: "rename"; tid: number; call: number; name: string };
type Screen = { kind: "list" } | { kind: "note"; place: Place; mark?: Mark; revision: number; fromList: boolean } | { kind: "name"; node: CallNode; initial: string; revision: number };
const empty: Book = { revision: 0, marks: [], aliases: [] };
const key = (module: string, relative: boolean, address: string) => JSON.stringify([module, relative, BigInt(address).toString(16)]);
interface Actions {
	list: () => void;
	note: (place: Place) => void;
	bookmark: (place: Place, selected: boolean) => void;
	rename: (node: CallNode) => void;
}
const Notebook = createContext({
	name: (node: CallNode) => node.name,
	mark: (_tid: number, _step: number): Mark | undefined => undefined,
	aliasKey: "",
	marks: empty.marks,
	actions: null as Actions | null,
});
export const useNotebook = () => useContext(Notebook);

export function NotebookWorkspace({ store, children, jump }: { store: ReturnType<typeof useTraceStore>; children: ReactNode; jump: (tid: number, step: number) => void }) {
	const file = store.workspace?.file?.id;
	const [book, setBook] = useState(empty), [screen, setScreen] = useState<Screen>();
	const serial = useRef(0);
	const writes = useRef(Promise.resolve());
	const live = useRef(true);
	const notify = store.setStatusMessage;
	const load = () => invoke<Book>("get_notebook", { id: file });
	useEffect(() => {
		live.current = true;
		const token = ++serial.current;
		if (file !== undefined) void load().then(data => {
			if (token === serial.current) setBook(data);
		}, e => { if (token === serial.current) notify(String(e)); });
		return () => { serial.current++; live.current = false; };
	}, [file, notify]);
	const aliasKey = useMemo(() => JSON.stringify(book.aliases), [book.aliases]);
	const names = useMemo(() => new Map(book.aliases.map(a => [key(a.module, a.relative, a.address), a.name])), [book.aliases]);
	const marks = useMemo(() => new Map(book.marks.map(m => [m.tid + "/" + m.step, m])), [book.marks]);
	const name = (node: CallNode) => names.size ? names.get(key(node.module, node.target_offset !== null, node.target_offset ?? node.target_va)) ?? node.name : node.name;

	async function save(revision: number, edit: Edit) {
		const data = await invoke<Book>("edit_notebook", { id: file, revision, edit });
		if (!live.current) return;
		setBook(old => old.revision > data.revision ? old : data);
		notify(store.workspace?.session.path.toLowerCase().endsWith(".atr") ? "Annotations saved to ATR." : "Annotations updated · Save Analysis As .atr to keep them.");
	}
	function withBook(open: (data: Book) => void | Promise<void>) {
		const token = ++serial.current;
		void writes.current.then(load).then(data => {
			if (serial.current !== token) return;
			setBook(data);
			return open(data);
		}).catch(e => { if (serial.current === token) notify(String(e)); });
	}
	const at = (data: Book, place: Place) => data.marks.find(m => m.tid === place.tid && m.step === place.step);
	function editNote(place: Place, fromList = false) {
		withBook(data => setScreen({ kind: "note", place, mark: at(data, place), revision: data.revision, fromList }));
	}
	const actions: Actions = {
		list: () => withBook(() => setScreen({ kind: "list" })),
		note: editNote,
		bookmark: (place, selected) => {
			writes.current = writes.current.then(async () => {
				const data = await load();
				await save(data.revision, { kind: "mark", ...place, bookmark: selected, note: at(data, place)?.note ?? "" });
			}).catch(e => { if (live.current) notify(String(e)); });
		},
		rename: node => withBook(data => {
			const id = key(node.module, node.target_offset !== null, node.target_offset ?? node.target_va);
			const alias = data.aliases.find(a => key(a.module, a.relative, a.address) === id);
			setScreen({ kind: "name", node, initial: alias?.name ?? node.name, revision: data.revision });
		}),
	};
	const close = () => { serial.current++; setScreen(undefined); };
	return <Notebook.Provider value={{ name, marks: book.marks, mark: (tid, step) => marks.get(tid + "/" + step), actions: file !== undefined && store.workspaceReady ? actions : null, aliasKey }}>
		{children}
		{screen?.kind === "list" && <MarksDialog marks={book.marks} close={close} edit={place => editNote(place, true)}
			toggle={m => actions.bookmark(m, !m.bookmark)} jump={m => { close(); jump(m.tid, m.step); }}/>}
		{screen?.kind === "note" && <AnnotationEditor kind="note" initial={screen.mark?.note ?? ""}
			close={screen.fromList ? () => setScreen({ kind: "list" }) : close}
			target={`T${screen.place.tid} · step #${screen.place.step.toLocaleString()} · call #${screen.place.call}`}
			save={note => save(screen.revision, { kind: "mark", ...screen.place, bookmark: !!screen.mark?.bookmark, note })}/>}
		{screen?.kind === "name" && <AnnotationEditor kind="name" original={screen.node.name} initial={screen.initial} close={close}
			target={`${screen.node.module} · ${screen.node.target_offset === null ? screen.node.target_va : "+" + screen.node.target_offset} · ${screen.node.name}`}
			save={value => save(screen.revision, { kind: "rename", tid: screen.node.tid, call: screen.node.id, name: value })}/>}
	</Notebook.Provider>;
}
