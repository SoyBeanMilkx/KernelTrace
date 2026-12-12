import { X } from "lucide-react";
import { type ReactNode, useContext, useId, useLayoutEffect } from "react";
import { Dialogs, type DialogSurface } from "./DialogLayer";

export function SurfaceDialog(props: DialogSurface) {
	const dialogs = useContext(Dialogs)!;
	const id = useId();
	useLayoutEffect(() => { dialogs.show(id, props); }, [dialogs, id, props]);
	useLayoutEffect(() => () => dialogs.hide(id), [dialogs, id]);
	return null;
}

export function DialogHeader({ title, icon, onClose }: { title: string; icon?: ReactNode; onClose: () => void }) {
	return <header className="dialog-heading">
		<h2>{icon}{title}</h2><md-icon-button aria-label={`Close ${title}`} onClick={onClose}><X size={16} /></md-icon-button>
	</header>;
}
