import { argbFromHex, Hct, hexFromArgb, SchemeMonochrome, SchemeTonalSpot, TonalPalette } from "@material/material-color-utilities";

export const themePresets = {
	Jade: "#29745b",
	Ocean: "#326aaa",
	Violet: "#7554a8",
	Rose: "#b3476a",
	Amber: "#ab691e",
} as const;

export type ThemeChoice = keyof typeof themePresets | "Custom";

export function normalizeSeed(value: unknown): string | null {
	if (typeof value !== "string") return null;
	const match = /^#?([0-9a-f]{6})$/i.exec(value.trim());
	return match ? "#" + match[1].toLowerCase() : null;
}

const materialRoles = [
	"primary", "onPrimary", "primaryContainer", "onPrimaryContainer",
	"secondary", "onSecondary", "secondaryContainer", "onSecondaryContainer",
	"tertiary", "onTertiary", "tertiaryContainer", "onTertiaryContainer",
	"surface", "onSurface", "surfaceVariant", "onSurfaceVariant", "surfaceContainerLowest",
	"surfaceContainerLow", "surfaceContainer", "surfaceContainerHigh", "surfaceContainerHighest",
	"inverseSurface", "inverseOnSurface", "inversePrimary", "outline", "outlineVariant",
	"error", "onError", "errorContainer", "onErrorContainer", "scrim", "shadow",
] as const;

export function applyTheme(seed: string) {
	const source = argbFromHex(seed);
	const hct = Hct.fromInt(source);
	const scheme = hct.chroma < 4 ? new SchemeMonochrome(hct, false, 0) : new SchemeTonalSpot(hct, false, 0);
	const style = document.documentElement.style;
	const set = (name: string, argb: number) => style.setProperty(name, hexFromArgb(argb));
	for (const role of materialRoles) {
		const name = role.replace(/[A-Z]/g, letter => "-" + letter.toLowerCase());
		set("--md-sys-color-" + name, scheme[role]);
	}
	const neutral = scheme.neutralVariantPalette;
	set("--color-muted", neutral.tone(36));
	set("--color-dim", neutral.tone(43));
	set("--color-rule", neutral.tone(92));
	set("--color-unobserved", neutral.tone(66));
	const primary = scheme.primaryPalette;
	const secondary = scheme.secondaryPalette;
	const tint = TonalPalette.fromHueAndChroma(primary.hue, Math.min(primary.chroma, 4));
	const traceRoles = [
		["call", secondary, 38, 96],
		["branch", secondary, 30, 93],
		["event", primary, 25, 90],
	] as const;
	for (const [role, palette, textTone, surfaceTone] of traceRoles) {
		set("--color-" + role, palette.tone(textTone));
		set("--color-" + role + "-surface", tint.tone(surfaceTone));
	}
	set("--color-match", primary.tone(85));
	set("--color-on-match", primary.tone(22));
	return hexFromArgb(scheme.surfaceContainer);
}
