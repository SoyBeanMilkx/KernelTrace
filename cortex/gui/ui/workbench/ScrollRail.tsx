import { useRef, type KeyboardEventHandler, type PointerEvent } from "react";

interface Props {
	label: string;
	height: number;
	fraction: number;
	position: number;
	value: number;
	max: number;
	onScrub: (fraction: number) => void;
	onKeyDown: KeyboardEventHandler<HTMLDivElement>;
}

export function ScrollRail({ label, height, fraction, position, value, max, onScrub, onKeyDown }: Props) {
	const grip = useRef(0);
	const thumb = Math.min(height, Math.max(24, height * fraction));
	const travel = height - thumb;
	const top = Math.min(1, Math.max(0, position)) * travel;
	function drag(e: PointerEvent<HTMLDivElement>) {
		if (!travel || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
		const y = e.clientY - e.currentTarget.getBoundingClientRect().top;
		onScrub(Math.min(1, Math.max(0, (y - grip.current) / travel)));
	}
	return <div role="scrollbar" className="scroll-rail" aria-label={label} aria-orientation="vertical"
		aria-valuemin={0} aria-valuemax={max} aria-valuenow={value} tabIndex={0} onKeyDown={onKeyDown}
		onPointerDown={e => {
			if (e.button !== 0 || !e.isPrimary) return;
			e.preventDefault();
			e.currentTarget.focus({ preventScroll: true });
			const offset = e.clientY - e.currentTarget.getBoundingClientRect().top - top;
			e.currentTarget.setPointerCapture(e.pointerId);
			const inside = offset >= 0 && offset <= thumb;
			grip.current = inside ? offset : thumb / 2;
			if (!inside) drag(e);
		}} onPointerMove={drag}>
		<div style={{ top, height: thumb }} />
	</div>;
}
