import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  base: process.env.VITE_BASE_PATH ?? "/",
  plugins: [react(), tailwindcss()],
  // three-lighting finds its tone-mapping LUTs next to its own module (`new URL(…,
  // import.meta.url)`); served unbundled in development, so the dev server finds them too.
  // KTX2Loader likewise finds three's Basis transcoder next to itself (the meadow kit's atlas, #125).
  optimizeDeps: {
    exclude: ["@moritzbrantner/three-lighting", "three/examples/jsm/loaders/KTX2Loader.js"],
  },
  build: {
    target: "es2023",
  },
});
