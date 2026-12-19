import { resolve } from 'node:path';
import { defineConfig } from 'vite';

const fixtureRoot = import.meta.dirname;

export default defineConfig({
  root: resolve(fixtureRoot, 'web'),
  build: {
    outDir: resolve(fixtureRoot, 'dist'),
    emptyOutDir: true,
    sourcemap: true,
  },
});
