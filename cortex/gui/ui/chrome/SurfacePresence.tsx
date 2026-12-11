import { type ReactElement, useEffectEvent, useLayoutEffect, useRef, useState } from "react";

export function SurfacePresence({ children, onExited }: {
	children: ReactElement | null | false;
	onExited?: () => void;
}) {
	const slot = useRef<HTMLDivElement>(null);
	const last = useRef<ReactElement | null>(null);
	const open = !!children;
	const [retained, setRetained] = useState(open);
	const notifyExit = useEffectEvent(() => onExited?.());

	useLayoutEffect(() => {
		if (children) last.current = children;
	}, [children]);
	useLayoutEffect(() => {
		if (open) {
			setRetained(true);
			return;
		}
		const surface = slot.current?.firstElementChild;
		if (!surface) return;
		if (surface instanceof HTMLDialogElement) surface.inert = true;
		let current = true;
		function finish() {
			if (!current) return;
			last.current = null;
			setRetained(false);
			notifyExit();
		}
		// Collect the surface's own transitions after applying its closing style.
		getComputedStyle(surface).opacity;
		const animations = surface.getAnimations();
		if (animations.length) void Promise.allSettled(animations.map(a => a.finished)).then(finish);
		else finish();
		return () => {
			current = false;
			if (surface instanceof HTMLDialogElement) surface.inert = false;
		};
	}, [open]);

	return <div ref={slot} className="surface-slot" data-exiting={!open || undefined} inert={!open}>
		{children || (retained && last.current)}
	</div>;
}
