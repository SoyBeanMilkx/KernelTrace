import { FitInput } from "./FitText";
import { Search, X } from "lucide-react";
import { useRef } from "react";

interface Props {
	label: string;
	value: string;
	onChange: (value: string) => void;
	placeholder?: string;
	hint?: string;
	className?: string;
}

export function SearchField({ label, value, onChange, placeholder = label, hint, className = "" }: Props) {
	const input = useRef<HTMLInputElement>(null);
	return <div className={`search-field ${className}`}>
		<Search size={14} aria-hidden="true" />
		<FitInput ref={input} type="search" aria-label={label} placeholder={placeholder} title={hint} value={value}
			onChange={e => onChange(e.target.value)} />
		{value && <md-icon-button type="button" aria-label={`Clear ${label.toLowerCase()}`}
			onClick={() => { onChange(""); input.current?.focus(); }}><X size={13} /></md-icon-button>}
	</div>;
}
