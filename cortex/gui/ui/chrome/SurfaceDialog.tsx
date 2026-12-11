import { X } from "lucide-react";
import { type ReactNode, type RefObject, useLayoutEffect, useRef } from "react";

interface Props {
	label: string;
	children: ReactNode;
	className?: string;
	initialFocus?: RefObject<HTMLElement | null>;
	onDismiss?: () => void;
}

export function SurfaceDialog({ label, children, className = "", initialFocus, onDismiss }: Props) {
	const dialog = useRef<HTMLDialogElement>(null);
	const backdropPress = useRef(false);
	useLayoutEffect(() => {
		const el = dialog.current!;
		el.showModal();
		(initialFocus?.current ?? el).focus({ preventScroll: true });
		return () => el.close();
	}, [initialFocus]);

	return <dialog ref={dialog} aria-label={label} tabIndex={-1} className={`surface-dialog ${className}`}
		onCancel={e => { e.preventDefault(); onDismiss?.(); }}
		onPointerDown={e => { backdropPress.current = e.target === e.currentTarget; }}
		onClick={e => { if (backdropPress.current && e.target === e.currentTarget) onDismiss?.(); }}>
		{children}
	</dialog>;
}

export function DialogHeader({ title, onClose }: { title: string; onClose: () => void }) {
	return <header className="dialog-heading">
		<h2>{title}</h2><md-icon-button aria-label={`Close ${title}`} onClick={onClose}><X size={16} /></md-icon-button>
	</header>;
}
