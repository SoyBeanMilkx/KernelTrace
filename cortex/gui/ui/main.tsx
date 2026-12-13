import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { DialogLayer } from "./chrome/DialogLayer";
import { App } from "./app";
import "./chrome/material";
import "./styles.css";

document.addEventListener("contextmenu", event => event.preventDefault());

createRoot(document.getElementById("root")!).render(
	<StrictMode>
		<DialogLayer><App /></DialogLayer>
	</StrictMode>,
);
