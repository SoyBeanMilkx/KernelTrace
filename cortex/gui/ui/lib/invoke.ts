import { invoke as call } from "@tauri-apps/api/core";
import { useSyncExternalStore } from "react";

export { Channel } from "@tauri-apps/api/core";

let active = 0;
const listeners = new Set<() => void>();

function subscribe(listener: () => void) {
	listeners.add(listener);
	return () => { listeners.delete(listener); };
}

export function useActivity() {
	return useSyncExternalStore(subscribe, () => active > 0);
}

export async function invoke<T>(...args: Parameters<typeof call>): Promise<T> {
	let visible = false;
	const delay = setTimeout(() => {
		visible = true;
		if (++active === 1) listeners.forEach(notify => notify());
	}, 240);
	try {
		return await call<T>(...args);
	} finally {
		clearTimeout(delay);
		if (visible && --active === 0) listeners.forEach(notify => notify());
	}
}
