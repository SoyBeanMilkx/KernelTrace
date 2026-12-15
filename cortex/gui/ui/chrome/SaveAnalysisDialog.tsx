import { FileArchive } from "lucide-react";
import type { useArchive } from "../state/useArchive";
import { SurfaceDialog } from "./SurfaceDialog";

type Props = ReturnType<typeof useArchive>["dialog"];

function focusSave(button: HTMLElementTagNameMap["md-filled-button"] | null) {
	if (button) void button.updateComplete.then(() => {
		if (button.closest(".surface-dialog[data-active]")) button.focus();
	});
}

export function SaveAnalysisDialog({ target, remaining, saving, error, cancel, confirm }: Props) {
	if (!target) return null;
	const title = saving ? "正在保存 ATR" : "退出前保存分析结果？";
	return <SurfaceDialog label={title} className="load-dialog" onDismiss={saving ? undefined : cancel}>
		<section className="p-6">
			<h2 className="dialog-title"><FileArchive size={21} />{title}</h2>
			<p className="mt-4 truncate text-left font-mono-code text-ui text-body" dir="rtl" title={target.path}>
				<bdi dir="ltr">{target.path}</bdi>
			</p>
			{saving ? <div className="mt-4" role="status">
				<md-linear-progress indeterminate aria-label="正在保存 ATR" />
				<p className="mt-2 text-ui text-muted">{remaining === 1 ? "保存完成后将自动退出。" : "正在写入分析文件，请稍候。"}</p>
			</div> : <>
				<p className="mt-2 text-title leading-5 text-body">
					{remaining > 1 ? "有两份记录待保存，请先选择如何处理这一份。" : "保存为 .atr 后，下次可直接打开分析结果。"}
				</p>
				{error && <p role="alert" className="mt-3 select-text break-all text-ui">{error}</p>}
				<footer className="mt-6 flex flex-wrap items-center gap-2">
					<md-text-button className="mr-auto" onClick={() => void confirm("discard")}>不保存</md-text-button>
					<md-filled-tonal-button onClick={cancel}>取消</md-filled-tonal-button>
					<md-filled-button key={target.id} ref={focusSave} onClick={() => void confirm("save")}>保存为 ATR…</md-filled-button>
				</footer>
			</>}
		</section>
	</SurfaceDialog>;
}
