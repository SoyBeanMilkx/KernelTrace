import { Check } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { formatBytes } from "../lib/format";
import { PanelId, TraceSessionInfo } from "../lib/types";

export interface MenuBarProps {
	session: TraceSessionInfo;
	openPanels: Record<PanelId, boolean>;
	onOpenFile: () => void;
	onLoadDemo: () => void;
	onShowMeta: () => void;
	onSaveLayout: () => void;
	onTogglePanel: (id: PanelId) => void;
	onFloatActive: () => void;
	onResetLayout: () => void;
	onJumpEntry: () => void;
	onJumpEnd: () => void;
	onClearScope: () => void;
	onFocusSp: () => void;
	onShowSettings: () => void;
}

type MenuKey = "file" | "view" | "navigate" | "settings";

interface MenuItem {
	label: string;
	shortcut?: string;
	checked?: boolean;
	disabled?: boolean;
	divider?: boolean;
	onClick?: () => void;
}

const PANEL_LABELS: { id: PanelId; label: string }[] = [
	{ id: "calltree", label: "Functions / Call Tree" },
	{ id: "trace", label: "Trace View" },
	{ id: "callgraph", label: "Call Graph" },
	{ id: "registers", label: "Registers" },
	{ id: "memory", label: "Memory (Hex + ASCII)" },
];

export function MenuBar(props: MenuBarProps) {
	const [openMenu, setOpenMenu] = useState<MenuKey | null>(null);
	const barRef = useRef<HTMLDivElement>(null);

	useEffect(() => {
		function handleMouseDown(e: MouseEvent) {
			if (barRef.current && !barRef.current.contains(e.target as Node)) {
				setOpenMenu(null);
			}
		}
		function handleKeyDown(e: KeyboardEvent) {
			if (e.key === "Escape") {
				setOpenMenu(null);
			} else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "o") {
				e.preventDefault();
				setOpenMenu(null);
				props.onOpenFile();
			} else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
				e.preventDefault();
				setOpenMenu(null);
				props.onSaveLayout();
			} else if ((e.ctrlKey || e.metaKey) && e.key === ",") {
				e.preventDefault();
				setOpenMenu(null);
				props.onShowSettings();
			}
		}
		window.addEventListener("mousedown", handleMouseDown);
		window.addEventListener("keydown", handleKeyDown);
		return () => {
			window.removeEventListener("mousedown", handleMouseDown);
			window.removeEventListener("keydown", handleKeyDown);
		};
	}, [props]);

	const menus: { key: MenuKey; label: string; items: MenuItem[] }[] = [
		{
			key: "file",
			label: "File",
			items: [
				{ label: "Open .ktr...", shortcut: "Ctrl+O", onClick: props.onOpenFile },
				{ label: "Load Demo Trace", onClick: props.onLoadDemo },
				{ label: "Header Metadata...", onClick: props.onShowMeta },
				{ label: "", divider: true },
				{ label: "Save Layout", shortcut: "Ctrl+S", onClick: props.onSaveLayout },
				{ label: "Export Slice...", disabled: true },
			],
		},
		{
			key: "view",
			label: "View",
			items: [
				...PANEL_LABELS.map((p) => ({
					label: p.label,
					checked: props.openPanels[p.id],
					onClick: () => props.onTogglePanel(p.id),
				})),
				{ label: "", divider: true },
				{ label: "Float Active Panel", onClick: props.onFloatActive },
				{ label: "Reset Default Layout", onClick: props.onResetLayout },
			],
		},
		{
			key: "navigate",
			label: "Navigate",
			items: [
				{ label: "Jump to Entry", onClick: props.onJumpEntry },
				{ label: "Jump to Last Step", onClick: props.onJumpEnd },
				{ label: "Clear Call Scope", onClick: props.onClearScope },
				{ label: "", divider: true },
				{ label: "Inspect SP in Memory", onClick: props.onFocusSp },
			],
		},
		{
			key: "settings",
			label: "Settings",
			items: [
				{ label: "Preferences...", shortcut: "Ctrl+,", onClick: props.onShowSettings },
			],
		},
	];

	const entryOff =
		props.session.entry_pc >= props.session.module_base
			? props.session.entry_pc - props.session.module_base
			: 0;

	return (
		<header
			ref={barRef}
			className="relative z-40 flex h-9 shrink-0 select-none items-center justify-between border-b border-[#dcdfe6] bg-[#f3f4f6] px-2.5 text-xs"
		>
			<div className="flex items-center gap-1">
				<span className="mr-2 font-semibold tracking-tight text-[#111214]">
					Cortex
				</span>

				{menus.map((m) => {
					const active = openMenu === m.key;
					return (
						<div key={m.key} className="relative">
							<button
								type="button"
								onClick={() => setOpenMenu(active ? null : m.key)}
								onMouseEnter={() => {
									if (openMenu !== null) {
										setOpenMenu(m.key);
									}
								}}
								className={`rounded-xs px-2 py-1 text-[12px] transition ${
									active
										? "bg-[#e2e4e9] text-[#111214]"
										: "text-[#3f434a] hover:bg-[#e8eaee] hover:text-[#111214]"
								}`}
							>
								{m.label}
							</button>

							{active && (
								<div className="absolute left-0 top-full mt-0.5 min-w-52 rounded border border-[#cfd3dc] bg-white py-1 shadow-md">
									{m.items.map((item, idx) => {
										if (item.divider) {
											return (
												<div
													key={idx}
													className="my-1 border-t border-[#eceef2]"
												/>
											);
										}
										return (
											<button
												key={item.label}
												type="button"
												disabled={item.disabled}
												onClick={() => {
													setOpenMenu(null);
													item.onClick?.();
												}}
												className={`flex w-full items-center justify-between px-2.5 py-1.5 text-left text-[12px] ${
													item.disabled
														? "cursor-default text-[#a3a9b5]"
														: "text-[#1f2329] hover:bg-[#f0f1f4] hover:text-[#111214]"
												}`}
											>
												<span className="flex items-center gap-2">
													<span className="flex h-3.5 w-3.5 items-center justify-center">
														{item.checked && (
															<Check className="h-3.5 w-3.5 text-[#111214]" />
														)}
													</span>
													<span>{item.label}</span>
												</span>
												{item.shortcut && (
													<span className="ml-6 font-mono-code text-[10.5px] text-[#8b919d]">
														{item.shortcut}
													</span>
												)}
											</button>
										);
									})}
								</div>
							)}
						</div>
					);
				})}
			</div>

			<div className="flex min-w-0 items-center gap-3 font-mono-code text-[11px] text-[#737984]">
				<span className="truncate font-medium text-[#111214]">
					{props.session.module_name || "unknown.so"}
				</span>
				<span>pid:{props.session.target_pid}</span>
				<span className="hidden lg:inline">entry:+0x{entryOff.toString(16)}</span>
				<span className="hidden md:inline text-[#9ca2ae]">
					{formatBytes(props.session.file_bytes)}
				</span>
			</div>
		</header>
	);
}
