import { Check, Copy } from "lucide-react";
import { useState } from "react";
import { keyboardContextMenu, useContextMenu } from "../chrome/ContextMenu";
import type { HexWord } from "../lib/types";
import { SelectableAction } from "../workbench/SelectableAction";

export function VectorRegisters({ values }: { values: (HexWord | null)[] }) {
	const menu = useContextMenu();
	const [copied, setCopied] = useState<number | null>(null);

	async function copy(i: number, value: HexWord) {
		await navigator.clipboard.writeText(value);
		setCopied(i);
		window.setTimeout(() => setCopied(current => current === i ? null : current), 900);
	}

	if (values.every(value => value == null)) {
		return <p className="px-1.5 py-2 font-sans text-ui text-muted">Q/V values unavailable for this step.</p>;
	}

	return <div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,39ch),1fr))] gap-x-2 gap-y-0.5">
		{values.map((value, i) => {
			const label = "V" + i;
			const alias = label + " / Q" + i;
			return <div key={label} className="flex min-w-0 flex-wrap items-start gap-x-1 rounded-md px-1.5 py-0.5 hover:bg-hover"
				onKeyDown={keyboardContextMenu} onContextMenu={e => value && menu(e, [
					{ icon: Copy, label: "Copy 128-bit value", run: () => copy(i, value) },
				])}>
				<span className="w-[3ch] shrink-0 font-medium text-muted" title={alias}>
					{copied === i ? <Check className="h-3 w-3 text-accent" /> : label}
				</span>
				{value ? <SelectableAction className="flex min-w-0 flex-[1_1_16ch] flex-wrap justify-end gap-x-[1ch] break-all text-right text-ink"
					aria-label={alias + " " + value} title={alias + " · Copy 128-bit value"} onClick={() => copy(i, value)}>
					<span>{value.slice(2, 18)}</span><span>{value.slice(18)}</span>
				</SelectableAction> : <span className="ml-auto text-dim" title="Unknown">—</span>}
			</div>;
		})}
	</div>;
}
