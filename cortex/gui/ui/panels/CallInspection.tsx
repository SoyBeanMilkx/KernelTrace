import { useEffect, useState } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { inspectKtrEvent } from "../lib/client";
import type { Inspection, InspectionValue, InspectionTarget } from "../lib/types";
import { InspectionAddress } from "./InspectionAddress";

function Value({ value }: { value: InspectionValue }) {
	const { text, raw, is_address } = value;
	const detail = is_address && raw ? <InspectionAddress key={raw} address={raw} /> : raw;
	if (raw === text) return <dd>{detail}</dd>;
	return <dd><span>{text}</span>{raw && text !== "NULL" && text !== "void" && <small>{detail}</small>}</dd>;
}

interface Props {
	fileId?: number;
	tid: number;
	target: InspectionTarget;
	fallback: () => Inspection;
}

export function CallInspection({ fileId, tid, target, fallback }: Props) {
	const [start, setStart] = useState(0);
	const kind = "call" in target ? "call" : "svc";
	const event = "call" in target ? target.call : target.svc;
	const key = [fileId, tid, kind, event, start].join("/");
	const [loaded, setLoaded] = useState<{key: string; data?: Inspection; error?: string}>();
	useEffect(() => {
		if (fileId === undefined) return;
		let live = true;
		const request = kind === "call" ? { call: event } : { svc: event };
		inspectKtrEvent(fileId, tid, request, start).then(
			data => { if (live) setLoaded({ key, data }); },
			error => { if (live) setLoaded({ key, error: String(error) }); },
		);
		return () => { live = false; };
	}, [key, fileId, tid, kind, event, start]);
	const current = loaded?.key === key ? loaded : undefined;
	const data = fileId === undefined ? fallback() : current?.data;
	if (!data) return <div className="inspection-state" role="status">{current?.error ?? "Reading call…"}</div>;
	return <div className="inspection-values">
		{data.method_count > 0 && <section>
			<div className="inspection-heading"><span>Native methods · {data.method_count.toLocaleString()}</span>
				{data.method_count > 16 && <span className="inspection-pages">
					<md-icon-button aria-label="Previous methods" disabled={!start} onClick={() => setStart(start - 16)}><ChevronLeft size={12}/></md-icon-button>
					{start + 1}–{Math.min(start + 16, data.method_count)}
					<md-icon-button aria-label="Next methods" disabled={start + 16 >= data.method_count} onClick={() => setStart(start + 16)}><ChevronRight size={12}/></md-icon-button>
				</span>}
			</div>
			{!data.methods.length && <div className="inspection-state">Method table unavailable</div>}
			{data.methods.map(m => <div className="native-method" key={m.index}>
				<span className="method-index">#{m.index}</span>
				<dl><dt>Name</dt><Value value={m.name}/><dt>Signature</dt><Value value={m.signature}/>
					<dt>Function</dt><Value value={m.function}/></dl>
			</div>)}
		</section>}
		{data.arguments.length > 0 && <section><h4 className="inspection-heading">{data.typed ? "Arguments" : "Argument registers"}</h4>
			<dl>{data.arguments.map(arg => <Pair key={arg.name} name={arg.name} value={arg.value}/>)}</dl>
			{data.variadic_registers.length > 0 && <details className="mt-1">
				<summary className="cursor-pointer text-muted">Remaining argument registers</summary>
				<dl>{data.variadic_registers.map(arg => <Pair key={arg.name} name={arg.name} value={arg.value}/>)}</dl>
			</details>}
		</section>}
		<dl className="inspection-return"><Pair name="Return" value={data.result}/></dl>
	</div>;
}

function Pair({ name, value }: { name: string; value: InspectionValue }) {
	return <><dt>{name}</dt><Value value={value}/></>;
}
