import { fileURLToPath } from "node:url";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react()],
  resolve: { alias: { "@": fileURLToPath(new URL("./ui", import.meta.url)) } },
  server: { port: 1430, strictPort: true, watch: { ignored: ["**/src-tauri/**", "**/target/**"] } },
  clearScreen: false,
  build: { target: "safari15", chunkSizeWarningLimit: 2000 },
});
