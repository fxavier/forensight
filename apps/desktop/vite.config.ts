import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  // Só para `tauri dev`; o endereço tem de coincidir com `devUrl`.
  server: { host: "127.0.0.1", port: 1420, strictPort: true },
});
