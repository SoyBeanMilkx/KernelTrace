import type { TraceStep } from "../lib/types";
import { SelectableAction } from "../workbench/SelectableAction";
import { useOpenReferences } from "./ReferenceWorkspace";

const tokens = /\b([xw](?:[12]?\d|30)|fp|lr|w?sp|nzcv)\b/gi;
const aliases: Record<string, number> = { fp: 29, lr: 30, sp: 31, wsp: 31, nzcv: 32 };

export function RegisterOperands({ row, select }: { row: TraceStep; select: () => void }) {
	const open = useOpenReferences();
	if (!open) return row.operands;
	return row.operands.split(tokens).map((text, i) => {
		if (!(i % 2)) return text;
		const register = aliases[text.toLowerCase()] ?? Number(text.slice(1));
		const inspect = () => {
			select();
			open({ panel: "trace", register, width: text.toLowerCase().startsWith("w") ? 4 : 8, tid: row.tid, step: row.step });
		};
		return <SelectableAction key={i} className="register-operand" title={text + " · source / uses / taint"}
			onClick={e => { e.stopPropagation(); inspect(); }}
			data-register={register} data-width={text.toLowerCase().startsWith("w") ? 4 : 8}>{text}</SelectableAction>;
	});
}
