import { useCallback, useEffect, useState } from "react";

export interface CortexSettings {
	codeFontSize: 11 | 12 | 13;
	rememberLayout: boolean;
}

const SETTINGS_KEY = "cortex.gui.settings.v1";

const DEFAULT_SETTINGS: CortexSettings = {
	codeFontSize: 12,
	rememberLayout: true,
};

function loadSettings(): CortexSettings {
	try {
		const raw = window.localStorage.getItem(SETTINGS_KEY);
		if (!raw) {
			return DEFAULT_SETTINGS;
		}
		const parsed = JSON.parse(raw) as Partial<CortexSettings>;
		const size = parsed.codeFontSize;
		return {
			codeFontSize: size === 11 || size === 12 || size === 13 ? size : 12,
			rememberLayout: parsed.rememberLayout !== false,
		};
	} catch {
		return DEFAULT_SETTINGS;
	}
}

export function useSettings() {
	const [settings, setSettings] = useState<CortexSettings>(loadSettings);

	useEffect(() => {
		document.documentElement.style.setProperty(
			"--cortex-code-size",
			`${settings.codeFontSize}px`,
		);
		try {
			window.localStorage.setItem(SETTINGS_KEY, JSON.stringify(settings));
		} catch {
			return;
		}
	}, [settings]);

	const updateSettings = useCallback((patch: Partial<CortexSettings>) => {
		setSettings((prev) => ({ ...prev, ...patch }));
	}, []);

	return { settings, updateSettings };
}
