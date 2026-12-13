import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
	plugins: [react(), tailwindcss()],
	clearScreen: false,
	server: {
		port: 1420,
		strictPort: true,
	},
	build: {
		outDir: "dist",
		rollupOptions: {
			output: { manualChunks: { theme: ["@material/material-color-utilities"], dockview: ["dockview-react"], react: ["react", "react-dom/client"] } },
		},
		target: ["es2022", "chrome105", "safari15"],
	},
});
