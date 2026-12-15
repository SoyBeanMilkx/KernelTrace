import { Check, ChevronDown } from "lucide-react";
import { useId, useState, type ReactNode } from "react";
import { FitLabel } from "./FitText";
import { menuProps } from "./material";

type Choice = string | number | boolean;

interface Props<T extends Choice> {
	label: string;
	accessibleLabel?: string;
	hideLabel?: boolean;
	value: T;
	options: readonly { value: T; label: string }[];
	onChange: (value: T) => void;
	disabled?: boolean;
	children?: ReactNode;
}

export function ChoiceField<T extends Choice>({ label, accessibleLabel = label, hideLabel, value, options, onChange, disabled, children }: Props<T>) {
	const id = useId();
	const [open, setOpen] = useState(false);
	const current = options.find(option => option.value === value)?.label ?? "";
	return <div className="choice-field">
		{!hideLabel && <label htmlFor={id} className="field-label">{label}</label>}
		<button id={id} type="button" className="field-control choice-trigger" disabled={disabled}
			aria-label={`${accessibleLabel}, ${current}`} aria-haspopup="listbox" aria-expanded={open} aria-controls={id + "-menu"}
			onClick={e => { e.currentTarget.focus({ preventScroll: true }); setOpen(!open); }} onKeyDown={e => {
				if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); setOpen(true); }
			}}>
			{children ?? <FitLabel>{current}</FitLabel>}
			<ChevronDown size={15} aria-hidden="true" />
		</button>
		<md-menu id={id + "-menu"} anchor={id} positioning="popover" yOffset={4} open={open}
			role="listbox" aria-label={accessibleLabel} defaultFocus="none" {...menuProps()}
			onopened={e => {
				const menu = e.currentTarget;
				if (!menu.open) return;
				const items = menu.items;
				const selected = items.find(item => item.selected) ?? items[0];
				for (const item of items) item.tabIndex = item === selected ? 0 : -1;
				selected?.focus();
			}}
			onclosed={e => { if (!e.currentTarget.open) setOpen(false); }}>
			{open && options.map(option => <md-menu-item key={String(option.value)} type="option" selected={option.value === value}
				aria-selected={option.value === value ? "true" : "false"} onclose-menu={e => {
					const { reason } = e.detail;
					if (reason.kind === "click-selection" || reason.key === "Enter" || reason.key === "Space") onChange(option.value);
				}}>
				<span slot="start" className="menu-check">{option.value === value && <Check size={15} />}</span>
				<span slot="headline">{option.label}</span>
			</md-menu-item>)}
		</md-menu>
	</div>;
}
