import path from "node:path";
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  resolve: { alias: { "@": path.resolve(__dirname, "./src") } },
  define: { "process.env.NODE_ENV": JSON.stringify("production") },
  publicDir: false,
  build: {
    target: "safari16",
    outDir: path.resolve(__dirname, "../site"),
    emptyOutDir: false,
    lib: { entry: path.resolve(__dirname, "src/site-tact.tsx"), formats: ["iife"], name: "TractusTact", fileName: () => "tact.js" },
  },
});
