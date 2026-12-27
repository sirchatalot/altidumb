import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  root: "ui",
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    // Only used when the interface runs in a browser, see src-tauri/examples/bridge.rs.
    proxy: { "/bridge": "http://127.0.0.1:1421" },
  },
  build: { outDir: "dist", emptyOutDir: true, target: "safari16" },
});
