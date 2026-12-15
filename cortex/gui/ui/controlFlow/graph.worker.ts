import { buildGraph, type Observations } from "./analysis";
import { packGraph, unpackGraph } from "./archive";
import { routeEdges } from "./routes";

self.onmessage = ({ data }: MessageEvent<{ saved: string } | { observations: Observations }>) => {
	if ("saved" in data) {
		self.postMessage({ graph: unpackGraph(data.saved) });
		return;
	}
	const analysis = buildGraph(data.observations);
	const graph = { ...analysis, layout: routeEdges(analysis.edges) };
	self.postMessage({ graph, saved: packGraph(graph) });
};
