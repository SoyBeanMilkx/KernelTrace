import type { RefAttributes, HTMLAttributes } from "react";
import scrollbars from "../styles/scrollbars.css?inline";
import "@material/web/button/filled-button.js";
import "@material/web/button/filled-tonal-button.js";
import "@material/web/button/text-button.js";
import "@material/web/checkbox/checkbox.js";
import "@material/web/chips/filter-chip.js";
import "@material/web/iconbutton/icon-button.js";
import type { CloseMenuEvent } from "@material/web/menu/menu.js";
import "@material/web/menu/menu.js";
import "@material/web/menu/menu-item.js";
import "@material/web/progress/linear-progress.js";
import "@material/web/switch/switch.js";

type ElementProps<Tag extends keyof HTMLElementTagNameMap, Keys extends keyof HTMLElementTagNameMap[Tag] = never> =
	RefAttributes<HTMLElementTagNameMap[Tag]> & HTMLAttributes<HTMLElementTagNameMap[Tag]> & Partial<Pick<HTMLElementTagNameMap[Tag], Keys>>;

type MenuEvent = Event & { currentTarget: HTMLElementTagNameMap["md-menu"] };

function styleMenu(menu: HTMLElement | null) {
	if (!menu?.shadowRoot) return;
	const style = menu.ownerDocument.createElement("style");
	style.textContent = scrollbars;
	menu.shadowRoot.append(style);
	return () => style.remove();
}

export function menuProps() {
	return { ref: styleMenu, quick: window.matchMedia("(prefers-reduced-motion: reduce)").matches };
}

declare module "react" {
	namespace JSX {
		interface IntrinsicElements {
			"md-filled-button": ElementProps<"md-filled-button", "disabled" | "type">;
			"md-filled-tonal-button": ElementProps<"md-filled-tonal-button", "disabled">;
			"md-text-button": ElementProps<"md-text-button", "type" | "disabled">;
			"md-filter-chip": ElementProps<"md-filter-chip", "selected" | "label">;
			"md-icon-button": ElementProps<"md-icon-button", "disabled" | "type">;
			"md-menu": ElementProps<"md-menu", "anchor" | "positioning" | "anchorCorner" | "menuCorner" | "open" | "defaultFocus" | "skipRestoreFocus" | "yOffset" | "quick"> & { onopened?: (event: MenuEvent) => void; onclosed?: (event: MenuEvent) => void };
			"md-menu-item": ElementProps<"md-menu-item", "disabled" | "type" | "selected"> & { "onclose-menu"?: (event: CloseMenuEvent) => void };
			"md-linear-progress": ElementProps<"md-linear-progress", "value" | "max" | "indeterminate">;
			"md-switch": ElementProps<"md-switch", "selected" | "disabled">;
			"md-checkbox": ElementProps<"md-checkbox", "checked" | "disabled">;
		}
	}
}
