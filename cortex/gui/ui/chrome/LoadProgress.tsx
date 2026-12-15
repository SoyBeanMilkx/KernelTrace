import { CircleAlert, FileClock } from "lucide-react";
import { DialogHeader, SurfaceDialog } from "./SurfaceDialog";
import { formatBytes } from "../lib/format";

import { LoadPhase } from "../lib/types";

const titles = { symbols: "正在加载 SO 符号", parsing: "正在解析 Trace", restoring: "正在载入 ATR 分析文件" };

export function LoadProgress({ name, read, total, phase, cancel }: { phase: LoadPhase | "symbols"; name: string; read: number; total: number; cancel: () => void }) {
	const percent = total ? Math.min(100, read / total * 100) : 0;
	return <SurfaceDialog label={titles[phase]} className="load-dialog">
		<section className="p-6 pb-4">
			<h2 className="dialog-title"><FileClock size={21} />{titles[phase]}</h2>
			<div className="my-4 truncate font-mono-code text-ui text-body" title={name}>{name}</div>
			<md-linear-progress value={percent} max={100} indeterminate={phase !== "parsing"} aria-label="解析进度" />
			{phase === "parsing" && <div className="mt-2 flex justify-between text-ui tabular-nums text-body">
				<span>{formatBytes(read)} / {formatBytes(total)}</span><strong className="text-accent">{percent.toFixed(1)}%</strong>
			</div>}
			<footer className="mt-5 flex justify-end"><md-filled-tonal-button onClick={cancel}>取消</md-filled-tonal-button></footer>
		</section>
	</SurfaceDialog>;
}

export function LoadError({ path, message, close, openFile, changeDirectory }: {
	path: string; message: string; close: () => void; openFile: () => void; changeDirectory: () => void;
}) {
	const scratchError = /Insufficient temporary index space|Cannot create temporary index/.test(message);
	return <SurfaceDialog label="文件打开失败" className="load-dialog" onDismiss={close}>
		<DialogHeader title="文件打开失败" icon={<CircleAlert size={21} />} onClose={close} />
		<div className="space-y-3 px-6 pb-5 text-ui">
			{path && <p className="break-all font-mono-code text-body">{path}</p>}
			{scratchError && <p>临时索引无法写入。可以选择另一块磁盘上的文件夹，继续打开这份记录。</p>}
			<p role="alert" className="select-text">{message}</p>
			<div className="flex flex-wrap justify-end gap-2 pt-2">
				<md-filled-tonal-button onClick={openFile}>打开其他文件…</md-filled-tonal-button>
				{scratchError && <md-filled-tonal-button onClick={changeDirectory}>更换临时目录…</md-filled-tonal-button>}
			</div>
		</div>
	</SurfaceDialog>;
}
