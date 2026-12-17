import path from "node:path";
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: { alias: { "@": path.resolve(__dirname, "./src") } },
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] }, fs: { allow: [__dirname, path.resolve(__dirname, "../crates/tractus-llm/assets")] } },
  build: { target: "safari17", rollupOptions: { input: { main: path.resolve(__dirname, "index.html"), tray: path.resolve(__dirname, "tray.html"), mini: path.resolve(__dirname, "mini.html") } } },
});
