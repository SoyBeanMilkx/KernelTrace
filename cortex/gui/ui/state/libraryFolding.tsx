import { createContext, useContext, useLayoutEffect, useMemo, useState, type ReactNode } from "react";

interface LibraryFolding {
	folded: boolean;
	toggle: () => void;
	saveAnchors: Set<() => void>;
}

const LibraryFoldingContext = createContext<LibraryFolding | null>(null);

export function LibraryFoldingProvider({ children }: { children: ReactNode }) {
	const [folded, setFolded] = useState(false);
	const [saveAnchors] = useState(() => new Set<() => void>());
	const value = useMemo(() => ({
		folded, saveAnchors,
		toggle() {
			for (const save of saveAnchors) save();
			setFolded(previous => !previous);
		},
	}), [folded, saveAnchors]);
	return <LibraryFoldingContext.Provider value={value}>{children}</LibraryFoldingContext.Provider>;
}

export function useLibraryFolding(saveAnchor: () => void) {
	const folding = useContext(LibraryFoldingContext);
	if (!folding) throw new Error("Library folding requires a workbench");
	const { saveAnchors } = folding;
	useLayoutEffect(() => {
		saveAnchors.add(saveAnchor);
		return () => { saveAnchors.delete(saveAnchor); };
	}, [saveAnchors, saveAnchor]);
	return folding;
}
