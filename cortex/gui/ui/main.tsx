import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { DialogLayer } from "./chrome/DialogLayer";
import { App } from "./app";
import "./chrome/material";
import "./styles.css";

createRoot(document.getElementById("root")!).render(
	<StrictMode>
		<DialogLayer><App /></DialogLayer>
	</StrictMode>,
);
