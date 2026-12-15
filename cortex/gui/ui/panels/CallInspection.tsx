import { Spinner } from "../chrome/Progress";
import { useEffect, useState } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { inspectKtrEvent } from "../lib/client";
import type { Inspection, InspectionValue, InspectionTarget, JniLink } from "../lib/types";
import { InspectionAddress } from "./InspectionAddress";

function Value({ value, jump }: { value: InspectionValue; jump?: (step: number) => void }) {
	const { text, raw, is_address, type_name, file } = value;
	const detail = is_address && raw ? <InspectionAddress key={raw} address={raw} /> : raw;
	const type = type_name && /^(?:j\w+|JNIEnv\*|JavaVM\*)$/.test(type_name) ? type_name : null;
	const showRaw = raw && raw !== text && text !== "NULL" && text !== "void" && !(text === "0" && raw === "0x0") && type !== "jsize";
	return <dd className={type ? "jni-value" : undefined} title={raw !== text ? raw ?? undefined : undefined}>
		<span>{text === raw ? detail : text}{showRaw && <small>{detail}</small>}</span>
		{file && <small className="file-origin">
			{file.path && <span title={file.path}>{file.path}</span>}
			{jump ? <button type="button" onClick={() => jump(file.step)}>Opened #{file.step}</button> : <>Opened #{file.step}</>}
		</small>}
		{type && <span className="jni-type" title={type === "jobject" ? "JNI reference · Java class and object contents are not part of the handle" : undefined}>{type}</span>}
	</dd>;
}

function HandleLinks({ links, input, jump }: { links: JniLink[]; input?: boolean; jump: (step: number) => void }) {
	if (!links.length) return null;
	return <section className="jni-links">
		<h4 className="inspection-heading" title={input
			? "Matching JNI returns in the preceding 256 calls"
			: "First three matching JNI arguments in the next 256 calls"}>
			{input ? "Matching inputs" : "Return handle used by"}
		</h4>
		{links.map(link => <button type="button" key={link.step + "/" + link.argument}
			title={`${link.method} · ${link.argument} · #${link.step}`} onClick={() => jump(link.step)}>
			<span className="truncate">{input && <span className="text-muted">{link.argument} ← </span>}{link.method}</span>
			<span>#{link.step}</span>
			{link.detail && <span className="jni-description">{link.detail.split(/(?=\()/).map((part, i) =>
				<span key={i}>{i > 0 && <wbr/>}{part}</span>)}</span>}
		</button>)}
	</section>;
}

interface Props {
	fileId: number;
	tid: number;
	target: InspectionTarget;
	onJumpStep?: (step: number) => void;
}

export function CallInspection({ fileId, tid, target, onJumpStep }: Props) {
	const [start, setStart] = useState(0);
	const kind = "call" in target ? "call" : "svc";
	const event = "call" in target ? target.call : target.svc;
	const key = [fileId, tid, kind, event, start].join("/");
	const [loaded, setLoaded] = useState<{key: string; data?: Inspection; error?: string}>();
	useEffect(() => {
		let live = true;
		const request = kind === "call" ? { call: event } : { svc: event };
		inspectKtrEvent(fileId, tid, request, start).then(
			data => { if (live) setLoaded({ key, data }); },
			error => { if (live) setLoaded({ key, error: String(error) }); },
		);
		return () => { live = false; };
	}, [key, fileId, tid, kind, event, start]);
	const current = loaded?.key === key ? loaded : undefined;
	const data = current?.data;
	if (!data) return <div className="inspection-state" role="status">{current?.error ?? <><Spinner/>Reading call…</>}</div>;
	const jni = data.jni;
	const index = jni && data.arguments.find(arg => arg.name === "index")?.value.text;
	const result = data.result.raw && data.result.raw !== "0x0" ? data.result.type_name : data.result.text;
	const element = jni?.method === "GetObjectArrayElement" || jni?.method === "SetObjectArrayElement";
	return <div className="inspection-values">
		{element && index && <div className="jni-operation">
			{jni.method === "GetObjectArrayElement" ? `array[${index}] → ${result}` : `array[${index}] ← value`}
		</div>}
		{jni && onJumpStep && <HandleLinks links={jni.inputs} input jump={onJumpStep}/>}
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
		{data.typed && data.arguments.length === 0 && <div className="inspection-state">No arguments</div>}
		{data.arguments.length > 0 && <section><h4 className="inspection-heading">{data.typed ? "Arguments" : "Argument registers"}</h4>
			<dl>{data.arguments.map(arg => <Pair jump={onJumpStep} key={arg.name} name={arg.name} value={arg.value}/>)}</dl>
			{data.variadic_registers.length > 0 && <details className="mt-1">
				<summary className="cursor-pointer text-muted">Remaining argument registers</summary>
				<dl>{data.variadic_registers.map(arg => <Pair key={arg.name} name={arg.name} value={arg.value}/>)}</dl>
			</details>}
		</section>}
		<dl className="inspection-return"><Pair name="Return" value={data.result}/></dl>
		{jni && onJumpStep && <HandleLinks links={jni.uses} jump={onJumpStep}/>}
	</div>;
}

function Pair({ name, value, jump }: { name: string; value: InspectionValue; jump?: (step: number) => void }) {
	return <><dt title={value.type_name} aria-label={value.type_name ? `${name} · ${value.type_name}` : undefined}>{name}</dt><Value value={value} jump={jump}/></>;
}
