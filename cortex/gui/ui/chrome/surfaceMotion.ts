export function afterSurfaceTransition(surface: Element, finish: () => void) {
	getComputedStyle(surface).opacity;
	const transitions = surface.getAnimations().filter(a => a instanceof CSSTransition);
	if (!transitions.length) {
		finish();
		return;
	}
	let current = true;
	void Promise.allSettled(transitions.map(t => t.finished)).then(() => { if (current) finish(); });
	return () => { current = false; };
}
