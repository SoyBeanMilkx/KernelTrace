export function FoldLibrariesButton({ folded, onToggle }: { folded: boolean; onToggle: () => void }) {
	return <md-filter-chip className="fold-chip shrink-0" label="Fold libraries" selected={folded}
		onClick={onToggle} title={folded ? "Show each library call" : "Group library calls under their caller"} />;
}
