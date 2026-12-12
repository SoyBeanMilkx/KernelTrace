import { type ReactElement, useLayoutEffect, useRef, useState } from "react";
import { afterSurfaceTransition } from "./surfaceMotion";

export function SurfacePresence({ children }: {
	children: ReactElement | null | false;
}) {
	const slot = useRef<HTMLDivElement>(null);
	const last = useRef<ReactElement | null>(null);
	const open = !!children;
	const [retained, setRetained] = useState(open);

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
		return afterSurfaceTransition(surface, () => {
			last.current = null;
			setRetained(false);
		});
	}, [open]);

	return <div ref={slot} className="surface-slot" data-exiting={!open || undefined} inert={!open}>
		{children || (retained && last.current)}
	</div>;
}
