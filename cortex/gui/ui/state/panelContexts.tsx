import { createContext, use, useContext, type ReactNode } from "react";
import type { TraceStep } from "../lib/types";
import type { useTraceStore } from "./trace";

type State = ReturnType<typeof useTraceStore>;

function panelContext<T>() {
	const context = createContext<T | null>(null);
	function usePanelState() {
		const state = useContext(context);
		if (!state) throw new Error("Panel must be inside the trace workspace");
		return state;
	}
	return [context.Provider, usePanelState] as const;
}

const [Session, useSessionPanel] = panelContext<NonNullable<State["session"]>>();
const [Calls, useCallPanels] = panelContext<State["calls"]>();
const [Memory, useMemoryPanel] = panelContext<State["memory"]>();
const [TraceView, useTraceView] = panelContext<State["traceView"]>();
const idleInstruction: State["instruction"] = { selectedStep: 0, selectedRow: null, currentRow: null, pending: false };
const Instruction = createContext(idleInstruction);
export function useInstruction(visible = true) {
	return visible ? use(Instruction) : idleInstruction;
}
export const CallInstruction = createContext<TraceStep | null>(null);
export { useSessionPanel, useCallPanels, useMemoryPanel, useTraceView };

export function PanelContexts({ state, children }: { state: State; children: ReactNode }) {
	const row = state.instruction.currentRow;
	return (
		<Session value={state.session}>
			<Calls value={state.calls}>
				<Memory value={state.memory}>
					<TraceView value={state.traceView}>
						<Instruction.Provider value={state.instruction}>
							<CallInstruction.Provider value={row?.call_target ? row : null}>{children}</CallInstruction.Provider>
						</Instruction.Provider>
					</TraceView>
				</Memory>
			</Calls>
		</Session>
	);
}
