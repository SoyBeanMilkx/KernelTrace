import { useEffect, useState } from "react";
import { useActivity } from "../lib/invoke";
import type { SearchProgress } from "../state/fileIndex";

export function Spinner() {
	return <span aria-hidden="true" className="activity-spinner"/>;
}

export function ActivityBar() {
	const busy = useActivity();
	return busy ? <div className="activity-bar" role="progressbar" aria-label="Background work in progress"/> : null;
}

export function SearchStatus({ scanned, total }: SearchProgress) {
	const [visible, setVisible] = useState(false);
	useEffect(() => {
		const timer = setTimeout(() => setVisible(true), 120);
		return () => clearTimeout(timer);
	}, []);
	if (!visible || !total) return null;
	const ratio = scanned / total;
	const percent = Math.floor(1000 * ratio) / 10;
	const label = `${scanned.toLocaleString()} / ${total.toLocaleString()} steps scanned`;
	return <div className="search-progress" title={label}>
		<div className="search-meter" role="progressbar" aria-label="Search progress" aria-valuetext={label}
			aria-valuemin={0} aria-valuenow={scanned} aria-valuemax={total}>
			<div style={{ transform: `scaleX(${ratio})` }}/>
		</div>
		<span>{label}</span>
		<strong>{scanned && !percent ? "<0.1" : percent.toFixed(1)}%</strong>
	</div>;
}

export function LoadingOverlay({ label }: { label: string }) {
	return <div role="status" className="wait-overlay wait-delayed">
		<span><Spinner/>{label}</span>
	</div>;
}
