import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  root: "web-local",
  base: "./",
  plugins: [react()],
  build: {
    outDir: "../out/linux-file-picker/ui",
    emptyOutDir: true,
    rollupOptions: { input: "web-local/file-picker.html" },
  },
});
