import { useReports } from "../reports/Workspace";
import { useNotebook } from "../analysis/Notebook";
import { useConditionSearch } from "../analysis/Workspace";
import type { Motion } from "../analysis/navigation";
import { Check, FileBox } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { formatBytes } from "../lib/format";
import { isTauriRuntime } from "../lib/client";
import { PanelId, TraceSessionInfo } from "../lib/types";
import { WindowControls } from "./WindowControls";
import { menuProps } from "./material";

export interface MenuBarProps {
	session?: TraceSessionInfo;
	onCallStep?: (mode: Motion) => void;
	openPanels: Record<PanelId, boolean>;
	onOpenFile: () => void;
	onOpenWithSymbols: () => void;
	onSaveAnalysis: () => void;
	canSaveAnalysis: boolean;
	canCompare: boolean;
	onCompare: () => void;
	canExportSlice: boolean;
	onExportSlice: () => void;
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

type MenuKey = "analysis" | "file" | "view" | "navigate" | "settings";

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
	{ id: "controlflow", label: "Control Flow / Loops / Hotspots" },
	{ id: "registers", label: "Registers" },
	{ id: "memory", label: "Memory (Hex + ASCII)" },
	{ id: "strings", label: "Strings" },
];

export function MenuBar(props: MenuBarProps) {
	const { session } = props;
	const reports = useReports();
	const { history, go } = reports.journal;
	const notebook = useNotebook().actions;
	const search = useConditionSearch();
	const entryOffset = session ? BigInt(session.entry_pc) - BigInt(session.module_base) : 0n;
	const isTauri = isTauriRuntime();
	const macTitleBar = isTauri && navigator.platform.startsWith("Mac");
	const winTitleBar = isTauri && !macTitleBar && /Win/i.test(navigator.platform || navigator.userAgent);
	const customTitleBar = macTitleBar || winTitleBar;
	const [openMenu, setOpenMenu] = useState<MenuKey | null>(null);
	const [keyboardMenu, setKeyboardMenu] = useState(false);
	const barRef = useRef<HTMLDivElement>(null);

	useEffect(() => {
		function handleMouseDown(e: MouseEvent) {
			if (barRef.current && !barRef.current.contains(e.target as Node)) {
				setOpenMenu(null);
			}
		}
		function handleKeyDown(e: KeyboardEvent) {
			if (e.altKey && ["ArrowLeft", "ArrowRight"].includes(e.key) && !document.querySelector('dialog[open], [role="dialog"]')) {
				e.preventDefault();
				go(history.cursor + (e.key === "ArrowLeft" ? -1 : 1));
				return;
			}
			if (document.querySelector("dialog[open]")) return;
			if (e.key === "Escape") {
				barRef.current?.querySelector<HTMLButtonElement>(".menu-trigger[aria-expanded=true]")?.focus();
				setOpenMenu(null);
			} else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "o") {
				e.preventDefault();
				setOpenMenu(null);
				props.onOpenFile();
			} else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
				e.preventDefault();
				setOpenMenu(null);
				if (props.canSaveAnalysis) props.onSaveAnalysis();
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
				{ label: "Open .ktr / .atr…", shortcut: "Ctrl+O", onClick: props.onOpenFile },
				{ label: "Open with SO symbols…", onClick: props.onOpenWithSymbols, disabled: !isTauri },
				{ label: "Save Analysis As .atr…", shortcut: "Ctrl+S", onClick: props.onSaveAnalysis, disabled: !props.canSaveAnalysis },
				{ label: "Trace Diff…", disabled: !props.canCompare, onClick: props.onCompare },
				{ label: "Header Metadata...", onClick: props.onShowMeta, disabled: !session },
				{ label: "", divider: true },
				{ label: "Save Layout", onClick: props.onSaveLayout, disabled: !session },
				{ label: "Export Slice…", disabled: !props.canExportSlice, onClick: props.onExportSlice },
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
			key: "analysis",
			label: "Analysis",
			items: [
				...([["profiler","Function Profiler / Flame Graph"],["timeline","Trace Timeline"],["compare","Compare Invocations"],
					["diagnostics","Recording Diagnostics"],["journal","Analysis Workspace"]] as const).map(([id,label]) =>
					({ label, checked: props.openPanels[id], disabled: !reports.ready, onClick: () => reports.reveal(id) })),
				{ label: "", divider: true },
				{ label: "Condition search…", disabled: !search, onClick: () => search?.() },
				{ label: "Trace Diff…", disabled: !props.canCompare, onClick: props.onCompare },
			],
		},
		{
			key: "navigate",
			label: "Navigate",
			items: [
				{ label: "Back", shortcut: "Alt+←", disabled: history.cursor <= 0, onClick: () => go(history.cursor - 1) },
				{ label: "Forward", shortcut: "Alt+→", disabled: history.cursor >= history.rows.length - 1, onClick: () => go(history.cursor + 1) },
				{ label: "Condition search…", disabled: !search, onClick: () => search?.() },
				{ label: "Bookmarks and notes…", disabled: !notebook, onClick: notebook?.list },
				{ label: "", divider: true },
				...([["Step over","over"],["Reverse step over","reverse"],["Step out","out"],["Back to call site","caller"]] as const)
					.map(([label, mode]) => ({ label, disabled: !props.onCallStep, onClick: () => props.onCallStep?.(mode) })),
				{ label: "", divider: true },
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

	return (
		<header
			ref={barRef}
			data-tauri-drag-region={customTitleBar ? "true" : undefined}
			data-titlebar={macTitleBar ? "mac" : winTitleBar ? "win" : undefined}
			className="app-bar relative z-40 flex shrink-0 items-center justify-between gap-4 px-4 text-ui"
		>
			<div className="flex select-none items-center gap-1">
				{menus.map((m) => {
					const active = openMenu === m.key;
					return (
						<div key={m.key} className="relative">
							<button
								id={`menu-trigger-${m.key}`} type="button" aria-haspopup="menu"
								disabled={!session && (m.key === "view" || m.key === "navigate" || m.key === "analysis")}
								onClick={e => {
									setKeyboardMenu(e.detail === 0);
									setOpenMenu(active ? null : m.key);
									if (active && e.detail > 0) e.currentTarget.blur();
								}}
								onMouseEnter={e => {
									if (openMenu !== null && !e.currentTarget.disabled) {
										setKeyboardMenu(false);
										setOpenMenu(m.key);
									}
								}}
								aria-expanded={active} className="menu-trigger"
								onKeyDown={e => {
									if (e.key !== "ArrowDown") return;
									e.preventDefault();
									setKeyboardMenu(true);
									setOpenMenu(m.key);
								}}
							>
								{m.label}
							</button>

							<md-menu anchor={`menu-trigger-${m.key}`} open={active} yOffset={5}
								aria-label={m.label} defaultFocus={keyboardMenu ? "first-item" : "none"}
								skipRestoreFocus {...menuProps()}
								onclosed={event => {
									if (!(event.currentTarget as HTMLElementTagNameMap["md-menu"]).open)
										setOpenMenu(current => current === m.key ? null : current);
								}}>
								{m.items.map((item, idx) => item.divider
									? <div key={idx} className="menu-divider" role="separator" />
									: <md-menu-item key={item.label} disabled={item.disabled} onClick={e => {
										if (item.disabled) return;
										if (e.detail === 0) document.getElementById(`menu-trigger-${m.key}`)?.focus();
										setOpenMenu(null);
										item.onClick?.();
									}}>
										{item.checked !== undefined && <span slot="start" className="menu-check">
											{item.checked && <Check size={16} />}
										</span>}
										<span slot="headline">{item.label}</span>
										{item.shortcut && <span slot="end" className="menu-shortcut">
											{navigator.platform.startsWith("Mac") ? item.shortcut.replace("Ctrl+", "⌘") : item.shortcut}
										</span>}
									</md-menu-item>)}
							</md-menu>
						</div>
					);
				})}
			</div>

			<div
				data-tauri-drag-region={customTitleBar ? "true" : undefined}
				className="flex h-full min-w-0 items-center gap-3"
			>
				{session && <div
					data-tauri-drag-region={customTitleBar ? "true" : undefined}
					className="session-meta flex min-w-0 select-none items-center gap-3 font-mono-code text-caption"
				>
					<FileBox size={14} aria-hidden="true" /><span className="session-module truncate font-medium">
						{session.module_name || "unknown.so"}
					</span>
					<span>PID {session.target_pid}</span>
					<span className="hidden lg:inline">entry +0x{(entryOffset > 0n ? entryOffset : 0n).toString(16)}</span>
					<span className="hidden md:inline">
						{formatBytes(session.file_bytes)}
					</span>
				</div>}
				{winTitleBar && <WindowControls />}
			</div>
		</header>
	);
}
