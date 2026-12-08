import path from "node:path";
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// 소개 사이트의 옆자리 택트(src/site-tact.tsx) → ../site/tact.js 한 파일. 사이트는 빌드 단계가 없어 이 결과물을 저장소에 둔다
// shortcut: 앱 택트(src/tact, tact-liquid.tsx)를 고치면 `pnpm --dir app build:site`를 다시 돌려 커밋해야 사이트에 반영된다. Pages 워크플로에 Node 단계를 넣으면 자동화할 수 있다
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
