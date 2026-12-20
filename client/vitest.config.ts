import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { defineConfig } from 'vitest/config';

const rootDir = path.dirname(fileURLToPath(import.meta.url));

export default defineConfig({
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
      '@tvos/phone-remote': path.resolve(rootDir, 'apps/phone-remote/src/index.ts')
    }
  },
  test: {
    include: [
      'packages/*/src/**/*.test.{ts,tsx}',
      'packages/*/tests/**/*.test.{ts,tsx}',
      'apps/*/src/**/*.test.{ts,tsx}',
      'apps/*/tests/**/*.test.{ts,tsx}'
    ],
    environment: 'node',
    pool: 'threads'
  }
});
