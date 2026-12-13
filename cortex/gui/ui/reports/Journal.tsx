import { useState } from "react";
import { ChevronLeft, ChevronRight, Save, X } from "lucide-react";
import { FitInput } from "../chrome/FitText";
import { useReports } from "./Workspace";
import { Export, fmt } from "./shared";
import type { View } from "./useJournal";

function describe(view: View) {
	return ["T" + view.tid, "#" + fmt(view.step), view.range && fmt(view.range[0]) + "–" + fmt(view.range[1] - 1), view.filter, view.query]
		.filter(Boolean)
		.join(" · ");
}

export function Journal() {
	const { journal, tabs, tab, setTabs, setTab, jump } = useReports();
	const { current, history, go, saved, setSaved, apply } = journal;
	const [name, setName] = useState("");
	const [recent, setRecent] = useState(false);
	function save() {
		const label = name.trim() || describe(current);
		setSaved([{ ...current, name: label }, ...saved.filter((v) => v.name !== label)]);
		setName("");
		setRecent(false);
		setTab(undefined);
	}
	return (
		<>
			<div className="report-tools">
				<div className="segments">
					<button
						aria-pressed={!tab && !recent}
						onClick={() => {
							setTab(undefined);
							setRecent(false);
						}}
					>
						Saved views
					</button>
					<button
						aria-pressed={!tab && recent}
						onClick={() => {
							setTab(undefined);
							setRecent(true);
						}}
					>
						History
					</button>
				</div>
				<button
					className="text-action"
					disabled={history.cursor <= 0}
					onClick={() => go(history.cursor - 1)}
					title="Back · Alt+Left"
				>
					<ChevronLeft size={16} />
				</button>
				<button
					className="text-action"
					disabled={history.cursor >= history.rows.length - 1}
					onClick={() => go(history.cursor + 1)}
					title="Forward · Alt+Right"
				>
					<ChevronRight size={16} />
				</button>
				{tabs.map((t, i) => (
					<span className="result-tab" key={i}>
						<button className="text-action" aria-pressed={t === tab} onClick={() => setTab(t)}>
							{t.title}
						</button>
						<button
							className="text-action"
							title="Close result"
							onClick={() => {
								setTabs(tabs.filter((v) => v !== t));
								if (t === tab) setTab(undefined);
							}}
						>
							<X size={14} />
						</button>
					</span>
				))}
			</div>
			{tab ? (
				<>
					<div className="report-tools">
						{fmt(tab.rows.length)} matches · T{tab.tid}
						<Export name="search-results" rows={tab.rows} />
					</div>
					<div className="report-scroll">
						{tab.rows.map((r, i) => (
							<button key={i} className="journal-row" onClick={() => jump(tab.tid, r.step)}>
								<strong>#{fmt(r.step)}</strong>
								<code>{r.instruction}</code>
								<span>{r.function}</span>
							</button>
						))}
					</div>
				</>
			) : recent ? (
				<div className="report-scroll">
					{history.rows.map((v, i) => (
						<button key={i} className="journal-row" aria-pressed={i === history.cursor} onClick={() => go(i)}>
							{describe(v)}
						</button>
					))}
				</div>
			) : (
				<>
					<form
						className="report-tools"
						onSubmit={(e) => {
							e.preventDefault();
							save();
						}}
					>
						<FitInput
							className="field-control flex-1 min-w-28"
							aria-label="View name"
							placeholder={describe(current)}
							value={name}
							onChange={(e) => setName(e.target.value)}
						/>
						<button className="text-action" type="submit">
							<Save size={14} />
							Save range &amp; filter
						</button>
					</form>
					<div className="report-scroll">
						{!saved.length && (
							<p className="report-message">
								Save the current thread, step, timeline selection and Trace filter on this device.
							</p>
						)}
						{saved.map((v, i) => (
							<div key={i} className="journal-item">
								<button className="journal-row" onClick={() => apply(v)}>
									<strong>{v.name}</strong>
									{v.name !== describe(v) && <span>{describe(v)}</span>}
								</button>
								<button
									className="text-action"
									title="Remove saved view"
									onClick={() => setSaved(saved.filter((item) => item !== v))}
								>
									<X size={14} />
								</button>
							</div>
						))}
					</div>
				</>
			)}
		</>
	);
}
