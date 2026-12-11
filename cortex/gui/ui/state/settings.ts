import { useCallback, useEffect, useLayoutEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { isTauriRuntime } from "../lib/client";
import { applyTheme, normalizeSeed, themePresets, type ThemeChoice } from "../lib/theme";

export interface CortexSettings {
	theme: ThemeChoice;
	customSeed: string | null;
	codeFontSize: 11 | 12 | 13;
	rememberLayout: boolean;
}

const SETTINGS_KEY = "cortex.gui.settings.v1";

const DEFAULT_SETTINGS: CortexSettings = {
	theme: "Jade",
	customSeed: null,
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
		const customSeed = normalizeSeed(parsed.customSeed);
		const theme = parsed.theme;
		const validTheme = typeof theme === "string" && (theme === "Custom" ? customSeed !== null : Object.hasOwn(themePresets, theme));
		return {
			theme: validTheme ? theme : DEFAULT_SETTINGS.theme,
			customSeed,
			codeFontSize: size === 11 || size === 12 || size === 13 ? size : 12,
			rememberLayout: parsed.rememberLayout !== false,
		};
	} catch {
		return DEFAULT_SETTINGS;
	}
}

export function useSettings() {
	const [settings, setSettings] = useState<CortexSettings>(loadSettings);

	const seed = settings.theme === "Custom" ? settings.customSeed ?? themePresets.Jade : themePresets[settings.theme];
	useLayoutEffect(() => {
		const background = applyTheme(seed);
		if (!isTauriRuntime()) return;
		const frame = requestAnimationFrame(() => {
			void getCurrentWindow().setBackgroundColor(background).catch(error => console.warn("Window background:", error));
		});
		return () => cancelAnimationFrame(frame);
	}, [seed]);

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
