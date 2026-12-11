import { DialogHeader, SurfaceDialog } from "./SurfaceDialog";
import { formatBytes } from "../lib/format";

import { LoadPhase } from "../lib/types";

const titles: Record<LoadPhase, string> = { parsing: "正在解析 Trace", restoring: "正在载入 ATR 分析文件" };

export function LoadProgress({ name, read, total, phase, cancel }: { phase: LoadPhase; name: string; read: number; total: number; cancel: () => void }) {
	const percent = total ? Math.min(100, read / total * 100) : 0;
	return <SurfaceDialog label={titles[phase]} className="load-dialog">
		<section className="p-6">
			<h2 className="dialog-title">{titles[phase]}</h2>
			<div className="my-3 truncate font-mono-code text-xs text-body">{name}</div>
			<md-linear-progress value={percent} max={100} indeterminate={phase !== "parsing"} aria-label="解析进度" />
			{phase === "parsing" && <div className="mt-2 flex justify-between text-xs tabular-nums text-body">
				<span>{formatBytes(read)} / {formatBytes(total)}</span><span>{percent.toFixed(1)}%</span>
			</div>}
			<md-text-button className="mt-4" onClick={cancel}>取消</md-text-button>
		</section>
	</SurfaceDialog>;
}

export function LoadError({ path, message, close, openFile, changeDirectory }: {
	path: string; message: string; close: () => void; openFile: () => void; changeDirectory: () => void;
}) {
	const scratchError = /Insufficient temporary index space|Cannot create temporary index/.test(message);
	return <SurfaceDialog label="文件打开失败" className="load-dialog" onDismiss={close}>
		<DialogHeader title="文件打开失败" onClose={close} />
		<div className="space-y-3 p-5 text-xs">
			{path && <p className="break-all font-mono-code text-body">{path}</p>}
			{scratchError && <p>临时索引无法写入。可以选择另一块磁盘上的文件夹，继续打开这份记录。</p>}
			<p className="select-text break-words text-body">{message}</p>
			<div className="flex justify-end gap-2">
				<md-filled-tonal-button onClick={openFile}>打开其他文件…</md-filled-tonal-button>
				{scratchError && <md-filled-tonal-button onClick={changeDirectory}>更换临时目录…</md-filled-tonal-button>}
			</div>
		</div>
	</SurfaceDialog>;
}
