import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { fileURLToPath, URL } from 'node:url'
import { defineConfig } from 'vite'

export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: {
      '@': fileURLToPath(new URL('./src', import.meta.url)),
    },
  },
  // Lets the Mermaid worker split each diagram type into its own chunk.
  worker: { format: 'es' },
  build: {
    rollupOptions: {
      onwarn(warning, warn) {
        // The optional workspace-preferences lookup is imported dynamically so
        // browser-only sessions and older backends can skip it; the static import
        // elsewhere already places the module in the main chunk.
        if (warning.code === 'INEFFECTIVE_DYNAMIC_IMPORT') return
        warn(warning)
      },
    },
  },
})
