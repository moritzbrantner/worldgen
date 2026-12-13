import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  base: process.env.VITE_BASE_PATH ?? "/",
  plugins: [react(), tailwindcss()],
  // three-lighting finds its tone-mapping LUTs next to its own module (`new URL(…,
  // import.meta.url)`); served unbundled in development, so the dev server finds them too.
  optimizeDeps: {
    exclude: ["@moritzbrantner/three-lighting"],
  },
  build: {
    target: "es2023",
  },
});
