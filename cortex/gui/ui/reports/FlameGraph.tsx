import { useMemo, useState } from "react";
import { SearchField } from "../chrome/SearchField";
import { fmt, Pending, useReport } from "./shared";
import { type Location, useReports } from "./Workspace";

interface Frame {
	name: string;
	module: string;
	parent: number | null;
	first: Location;
	steps: number;
	own: number;
	calls: number;
}
function layout(frames: Frame[], focus: number) {
	const children = new Map<number, number[]>();
	frames.forEach(({ parent }, i) => {
		const key = parent ?? -1;
		if (!children.has(key)) children.set(key, []);
		children.get(key)!.push(i);
	});
	const root = children.get(-1) ?? [];
	const total = frames[focus]?.steps ?? root.reduce((n, i) => n + frames[i].steps, 0);
	const blocks: { i: number; left: number; width: number; depth: number }[] = [];
	const stack = [{ ids: frames[focus] ? [focus] : root, left: 0, depth: 0 }];
	let levels = 0;
	while (stack.length) {
		const next = stack.pop()!;
		let left = next.left;
		for (const i of next.ids) {
			const width = (frames[i].steps * 100) / total;
			if (width >= 0.03) {
				blocks.push({ i, left, width, depth: next.depth });
				levels = Math.max(levels, next.depth + 1);
				const ids = children.get(i);
				if (ids) stack.push({ ids, left, depth: next.depth + 1 });
			}
			left += width;
		}
	}
	return { blocks, levels, total };
}

export function FlameGraph({ scope, visible }: { scope: { tid: number | null }; visible: boolean }) {
	const [fold, setFold] = useState(false);
	const [query, setQuery] = useState("");
	const { data, error } = useReport<Frame[]>({ kind: "flame", scope, fold }, visible);
	return (
		<>
			<div className="report-tools">
				<SearchField label="Highlight function or module" value={query} className="min-w-24 flex-1" onChange={setQuery} />
				<button className="text-action" aria-pressed={fold} onClick={() => setFold(!fold)}>
					{fold ? "Show libraries" : "Fold libraries"}
				</button>
			</div>
			{data ? (
				<Frames key={JSON.stringify([scope, fold])} frames={data} all={scope.tid === null} query={query.trim().toLowerCase()} />
			) : (
				<Pending error={error} />
			)}
		</>
	);
}
function Frames({ frames, query, all }: { frames: Frame[]; query: string; all: boolean }) {
	const { load, compare } = useReports();
	const [focus, setFocus] = useState(-1);
	const [hover, setHover] = useState<number>();
	const { blocks, levels, total } = useMemo(() => layout(frames, focus), [frames, focus]);
	const selected = frames[focus],
		info = frames[hover ?? focus];
	const found = (f: Frame) => (f.name + " " + f.module).toLowerCase().includes(query);
	const match = query ? frames.findIndex(found) : -1;
	function zoom(i: number) {
		setFocus(i);
		setHover(undefined);
	}
	return (
		<>
			<div className="report-tools">
				<button className="text-action" disabled={!selected} onClick={() => zoom(-1)}>
					All stacks
				</button>
				{selected && (
					<>
						<button className="text-action" onClick={() => zoom(selected.parent ?? -1)}>
							Up one level
						</button>
						<button className="text-action" onClick={() => void load(selected.first, (n) => compare(n, false, all))}>
							View invocations
						</button>
					</>
				)}
				{query && (
					<button className="text-action" disabled={match < 0} onClick={() => zoom(match)}>
						{match < 0 ? "No matches" : "Zoom to match"}
					</button>
				)}
				<span>{fmt(total)} steps</span>
			</div>
			<div className="report-caption">
				{info
					? [info.module, info.name, fmt(info.calls) + " calls", fmt(info.own) + " self", fmt(info.steps) + " inclusive"].join(
							" · "
						)
					: "Width represents observed steps. Select a frame to zoom."}
			</div>
			<div className="flame-scroll graph-paper">
				<div key={focus} className="flame-plot" style={{ height: levels * 26 }} onMouseLeave={() => setHover(undefined)}>
					{blocks.map(({ i, left, width, depth }) => {
						const f = frames[i];
						return (
							<button
								key={i}
								title={f.name + " · " + fmt(f.steps) + " steps"}
								data-match={query ? found(f) : undefined}
								style={
									{
										left: left + "%",
										width: width + "%",
										bottom: depth * 26,
										"--tone": 14 + ((depth * 7 + i * 3) % 24) + "%",
									} as React.CSSProperties
								}
								onMouseEnter={() => setHover(i)}
								onFocus={() => setHover(i)}
								onClick={() => zoom(i)}
							>
								{f.name}
							</button>
						);
					})}
				</div>
			</div>
		</>
	);
}
