import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

const rootDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');

export default defineConfig({
  base: './',
  plugins: [react()],
  resolve: {
    alias: {
      '@tvos/protocol': path.resolve(rootDir, 'packages/protocol/src/index.ts'),
      '@tvos/ui-kit/tokens': path.resolve(rootDir, 'packages/ui-kit/src/tokens.ts'),
      '@tvos/ui-kit': path.resolve(rootDir, 'packages/ui-kit/src/index.ts'),
      '@tvos/mock-core': path.resolve(rootDir, 'packages/mock-core/src/index.ts'),
    },
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
  },
});
