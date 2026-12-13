import { useCallPanels } from "../state/panelContexts";
import { FitButton } from "./FitText";

export function CallScope() {
	const { includeChildren, setIncludeChildren } = useCallPanels();
	return <FitButton type="button" className="text-action shrink-0" aria-pressed={includeChildren}
		title="Toggle child calls in Trace and Control Flow" onClick={() => setIncludeChildren(!includeChildren)}>
		{includeChildren ? "With callees" : "Self only"}
	</FitButton>;
}
