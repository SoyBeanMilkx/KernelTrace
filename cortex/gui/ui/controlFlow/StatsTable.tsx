import { useVirtualizer } from "@tanstack/react-virtual";
import { type ReactNode, useRef } from "react";

const headerHeight = 30;

export function StatsTable({ header, columns, count, cells }: {
	header: ReactNode; columns: number; count: number; cells: (index: number) => ReactNode;
}) {
	const viewport = useRef<HTMLDivElement>(null);
	const rows = useVirtualizer({
		count, getScrollElement: () => viewport.current, estimateSize: () => 30, scrollMargin: headerHeight, overscan: 8,
	});
	const items = rows.getVirtualItems();
	const top = items.length ? items[0].start - headerHeight : 0;
	const bottom = rows.getTotalSize() - (items.length ? items[items.length - 1].end - headerHeight : 0);
	function spacer(height: number) {
		return height > 0 && <tr aria-hidden="true"><td colSpan={columns} style={{ height, padding: 0, border: 0 }}/></tr>;
	}
	return <div className="cfg-scroll" ref={viewport}><table aria-rowcount={count + 1}>
		<thead style={{ height: headerHeight }}><tr>{header}</tr></thead><tbody>
			{spacer(top)}
			{items.map(row => <tr key={row.key} ref={rows.measureElement} data-index={row.index} aria-rowindex={row.index + 2}>{cells(row.index)}</tr>)}
			{spacer(bottom)}
		</tbody>
	</table></div>;
}
