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
      '@tvos/reconciler/quickjs': path.resolve(rootDir, 'packages/reconciler/src/quickjs.ts'),
      '@tvos/reconciler/canvas': path.resolve(rootDir, 'packages/reconciler/src/canvas.ts'),
      '@tvos/reconciler': path.resolve(rootDir, 'packages/reconciler/src/index.ts'),
      '@tvos/ui-kit/tokens': path.resolve(rootDir, 'packages/ui-kit/src/tokens.ts'),
      '@tvos/ui-kit': path.resolve(rootDir, 'packages/ui-kit/src/index.ts'),
      '@tvos/mock-core': path.resolve(rootDir, 'packages/mock-core/src/index.ts'),
      '@tvos/tv-shell': path.resolve(rootDir, 'apps/tv-shell/src/index.ts'),
      '@tvos/phone-remote': path.resolve(rootDir, 'apps/phone-remote/src/index.ts'),
    },
  },
  server: {
    port: 5173,
  },
  preview: {
    port: 4173,
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    rollupOptions: {
      input: {
        main: path.resolve(rootDir, 'apps/simulator/index.html'),
        gallery: path.resolve(rootDir, 'apps/simulator/gallery.html'),
      },
    },
  },
});
