import { Confidence } from "../chrome/Confidence";
import { BranchAt } from "../analysis/BranchDetail";
import { ArrowUpRight } from "lucide-react";
import { reasons, type Diff, type FunctionDelta, type Pair, type Site } from "./model";

type Jump = (step: number) => void;
type Side = {file:number;tid:number};
interface Navigation { jumpA: Jump; jumpB: Jump }

function StepLink({ label, site, jump }: { label: string; site: Site | null; jump: Jump }) {
	if (!site) return <div className="diff-step"><span className="diff-field-label">{label} · End of range</span></div>;
	return <button type="button" className="diff-step" aria-label={label + " jump to step " + site.step + " · " + site.location + " · " + site.instruction}
		onClick={() => jump(site.step)}>
		<span className="diff-step-heading"><span>{label}</span><strong className="font-mono-code">#{site.step.toLocaleString()}</strong><ArrowUpRight size={15} aria-hidden="true"/></span>
		<code>{site.instruction}</code><span className="diff-location font-mono-code">{site.location}</span>
		{(site.function || site.target) && <small>{site.function}{site.target && " → " + site.target}</small>}
	</button>;
}

function StepPair({ pair, jumpA, jumpB }: { pair: Pair } & Navigation) {
	return <div className="diff-step-pair"><StepLink label="Left" site={pair.left} jump={jumpA}/><StepLink label="Right" site={pair.right} jump={jumpB}/></div>;
}

export function PathResult({ result, left, right, jumpA, jumpB }: { result: Diff; left:Side; right:Side } & Navigation) {
	return <section className="diff-result"><h3>{reasons[result.reason]} · <Confidence level={result.confidence} /></h3>
		{result.confidence === "inferred" && <p>Matched by recorded paths and offsets. Module builds are unverified.</p>}
		<p>{result.matched.toLocaleString()} matching records in the selected ranges</p>
		{result.reason !== "equal" && <StepPair pair={result.at} jumpA={jumpA} jumpB={jumpB}/>}
		{result.previous && <><h4>Last matching record</h4><StepPair pair={result.previous} jumpA={jumpA} jumpB={jumpB}/></>}
		{[result.previous,result.at].map((pair,i)=>pair && result.reason!=="equal" && [pair.left,pair.right].some(site=>site && /^(?:b[c]?\.|cb[n]?z\b|tb[n]?z\b)/i.test(site.instruction)) && <div key={i} className="diff-step-pair">
			{([["Left",pair.left,left,jumpA],["Right",pair.right,right,jumpB]] as const).map(([label,site,side,jump])=><div key={label}><small>{label} · {site ? "#"+site.step : "End of range"}</small>{site && <BranchAt {...side} step={site.step} jump={jump}/>}</div>)}
		</div>)}
	</section>;
}

export function FunctionResult({ ranking, jumpA, jumpB }: { ranking: FunctionDelta[] } & Navigation) {
	return <section className="diff-result"><h3>Changed functions · whole threads</h3>
		{ranking.length ? <><p>Top {ranking.length} by change in self steps, then call count. Identity uses recorded paths and offsets. Builds are unverified. Unmapped locations stay separate.</p>
			<div className="diff-table"><table><thead><tr><th>Function</th><th>Calls L / R</th><th>Subcalls L / R</th>
				<th>Self steps L / R</th><th>Left</th><th>Right</th></tr></thead>
				<tbody>{ranking.map((f, i) => <tr key={i}><td title={f.location}>{f.name || f.location} · <Confidence level={f.confidence} /></td>
					{(["calls", "child_calls", "self_steps"] as const).map(k => <td key={k}>{f.left[k].toLocaleString()} / {f.right[k].toLocaleString()}</td>)}
					{([f.left.first, f.right.first] as const).map((first, i) => <td key={i}>{first === null ? "—" :
						<button type="button" className="text-action" onClick={() => (i ? jumpB : jumpA)(first)}>#{first}</button>}</td>)}</tr>)}</tbody>
			</table></div></> : <p>Counts match for the indexed locations. Module builds are unverified.</p>}
	</section>;
}
