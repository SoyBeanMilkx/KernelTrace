import { FitInput, FitLabel } from "./FitText";
import { Check, Pipette } from "lucide-react";
import { useId, useState } from "react";
import { argbFromHex, lstarFromArgb } from "@material/material-color-utilities";
import { normalizeSeed, themePresets, type ThemeChoice } from "../lib/theme";
import type { CortexSettings } from "../state/settings";

export function ThemeControl({ settings, onUpdate }: {
	settings: CortexSettings;
	onUpdate: (patch: Partial<CortexSettings>) => void;
}) {
	const group = useId();
	const [draft, setDraft] = useState<string | null>(null);
	const [invalid, setInvalid] = useState(false);
	const custom = settings.customSeed ?? (settings.theme === "Custom" ? themePresets.Jade : themePresets[settings.theme]);
	const colors = { ...themePresets, Custom: custom };
	function choose(theme: ThemeChoice) {
		setDraft(null);
		setInvalid(false);
		onUpdate(theme === "Custom" ? { theme, customSeed: custom } : { theme });
	}
	function commit() {
		if (draft === null) return;
		const seed = normalizeSeed(draft);
		if (!seed) { setInvalid(true); return; }
		onUpdate({ customSeed: seed });
		setDraft(null);
		setInvalid(false);
	}
	return <fieldset className="theme-control">
		<legend>Theme color</legend>
		<div className="theme-options">
			{(Object.keys(colors) as ThemeChoice[]).map(name => {
				const selected = settings.theme === name;
				const color = colors[name];
				return <label key={name} className="theme-option">
					<input className="sr-only" type="radio" name={group} checked={selected} onChange={() => choose(name)} />
					<span className="theme-swatch" style={{ backgroundColor: color, color: lstarFromArgb(argbFromHex(color)) > 50 ? "#151515" : "#fff" }}>
						{selected ? <Check size={15} strokeWidth={2.5} /> : name === "Custom" && <Pipette size={14} />}
					</span>
					<FitLabel>{name}</FitLabel>
				</label>;
			})}
		</div>
		<div className="expand-fields" inert={settings.theme !== "Custom"}><div>
			<div className="theme-custom">
				<label htmlFor={group + "-hex"}>Seed color</label>
				<div className="theme-seed-field search-field">
					<input type="color" aria-label="Pick seed color" value={custom}
						onInput={event => { setDraft(null); setInvalid(false); onUpdate({ customSeed: event.currentTarget.value }); }} />
					<FitInput id={group + "-hex"} type="text" aria-label="Seed color hex" spellCheck={false}
						autoComplete="off" aria-invalid={invalid} aria-describedby={invalid ? group + "-error" : undefined}
						value={draft ?? custom.toUpperCase()} onChange={event => { setDraft(event.target.value); setInvalid(false); }}
						onBlur={commit} onKeyDown={event => {
							if (event.key === "Enter") { event.preventDefault(); commit(); }
							if (event.key === "Escape" && draft !== null) {
								event.preventDefault(); event.stopPropagation(); setDraft(null); setInvalid(false);
							}
						}} />
				</div>
				{invalid && <span id={group + "-error"} role="alert">Enter a six-digit hex color.</span>}
			</div>
		</div></div>
	</fieldset>;
}
