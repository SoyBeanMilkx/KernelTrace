import { useLayoutEffect, useRef, useState, type ComponentProps, type ReactNode } from "react";

function FitBox({ text, className, children, field = false, title }: {
	text: string; className: string; children: ReactNode; field?: boolean; title?: string;
}) {
	const box = useRef<HTMLSpanElement>(null);
	useLayoutEffect(() => {
		const slot = box.current!;
		const sample = slot.firstElementChild!;
		let space: DOMRectReadOnly | undefined;
		let ink: DOMRectReadOnly | undefined;
		const observer = new ResizeObserver(entries => {
			for (const entry of entries) {
				if (entry.target === slot) space = entry.contentRect;
				else ink = entry.contentRect;
			}
			if (!space?.width || !space.height || !ink?.width || !ink.height) return;
			const inset = field ? 2 : space.width < ink.width ? 1 : 0;
			const width = Math.max(0, space.width - inset);
			const scale = Math.min(1, width / ink.width, space.height / ink.height);
			slot.style.setProperty("--fit-size", `${Math.floor(scale * 10000) / 100}%`);
		});
		observer.observe(slot);
		observer.observe(sample);
		return () => observer.disconnect();
	}, [field]);
	return <span className={`fit-box ${className}`} ref={box} title={title}>
		<span aria-hidden="true" className="fit-sample">{text || "\u200b"}</span>
		{children}
	</span>;
}

export function FitLabel({ children, className = "", title }: { children: string; className?: string; title?: string }) {
	return <FitBox text={children} className={`fit-label ${className}`} title={title}>
		<span className="fit-value">{children}</span>
	</FitBox>;
}

export function FitButton({ children, ...props }: Omit<ComponentProps<"button">, "children"> & { children: string }) {
	return <button {...props}><FitLabel>{children}</FitLabel></button>;
}

export function FitInput({ className = "", value, defaultValue, placeholder, title, onInput, onBlur, ...props }: ComponentProps<"input">) {
	const [draft, setDraft] = useState(() => String(defaultValue ?? ""));
	const text = String(value ?? draft);
	return <FitBox text={text || placeholder || ""} className={`fit-field ${className}`} field title={text || title}>
		<input {...props} className="fit-value" value={value} defaultValue={defaultValue} placeholder={placeholder}
			onInput={e => { onInput?.(e); if (value === undefined) setDraft(e.currentTarget.value); }}
			onBlur={e => { onBlur?.(e); if (value === undefined) setDraft(e.currentTarget.value); }} />
	</FitBox>;
}
