import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
// @ts-expect-error ESM script without .d.ts
import { lintSource, lintUiPaths } from '../../../scripts/lint-ui-zones.mjs';

const CLIENT_ROOT = resolve(fileURLToPath(new URL('../../..', import.meta.url)));

describe('static Zone A0 -> A1 -> B, token, and Kill-List linter (< 50 ms)', () => {
  it('passes packages/ui-kit with 0 violations in < 50 ms', () => {
    const result = lintUiPaths(CLIENT_ROOT, ['packages/ui-kit']);
    expect(result.violations).toEqual([]);
    expect(result.filesScanned).toBeGreaterThan(20);
    expect(result.elapsedMs).toBeLessThan(50);
  });

  it('passes valid positive Zone B screen fixture composing Zone A1 primitives', () => {
    const validScreen = `
      import type { ReactElement } from 'react';
      import { GlassModal, Stack, Text, TvCatalogTemplate } from '@tvos/ui-kit';
      export function SampleScreen(): ReactElement {
        return (
          <Stack direction="column">
            <TvCatalogTemplate appName="Cinema" navItems={[]} activeNavId="featured" items={[]} />
            <GlassModal title="Audio" subtitle="Choose track">
              <Text role="bodyMd">Spatial Audio</Text>
            </GlassModal>
          </Stack>
        );
      }
    `;
    expect(lintSource('apps/tv-shell/src/components/SampleScreen.tsx', validScreen)).toEqual([]);
  });

  const NEGATIVE_FIXTURES: ReadonlyArray<{
    id: string;
    relPath: string;
    code: string;
    expectedRule: string;
  }> = [
    {
      id: 'raw reconciler View in Zone A1 composite',
      relPath: 'packages/ui-kit/src/composites/BadCard.tsx',
      code: `import { View } from '@tvos/reconciler'; export const Bad = () => <View />;`,
      expectedRule: '[zone/raw-reconciler]',
    },
    {
      id: 'raw reconciler Text in Zone B screen',
      relPath: 'apps/tv-shell/src/components/BadScreen.tsx',
      code: `import { Text } from '@tvos/reconciler'; export const Bad = () => <Text>Hi</Text>;`,
      expectedRule: '[zone/raw-reconciler]',
    },
    {
      id: 'reverse DAG: Zone A0 atom importing Zone A1 composite',
      relPath: 'packages/ui-kit/src/atoms/BadAtom.tsx',
      code: `import { GlassModal } from '../composites/GlassModal.js'; export const x = GlassModal;`,
      expectedRule: '[dag/order]',
    },
    {
      id: 'reverse DAG: Zone A1 composite importing Zone A1 template',
      relPath: 'packages/ui-kit/src/composites/BadComp.tsx',
      code: `import { TvCatalogTemplate } from '../templates/TvCatalogTemplate.js'; export const x = TvCatalogTemplate;`,
      expectedRule: '[dag/order]',
    },
    {
      id: 'tokens.ts importing @tvos/reconciler',
      relPath: 'packages/ui-kit/src/tokens.ts',
      code: `import { View } from '@tvos/reconciler'; export const x = View;`,
      expectedRule: '[dag/a0-tokens]',
    },
    {
      id: 'hardcoded #hex literal in Zone A1',
      relPath: 'packages/ui-kit/src/composites/HexLeak.tsx',
      code: `export const BAD = '#FF0000';`,
      expectedRule: '[token/hex]',
    },
    {
      id: 'hardcoded 0xRRGGBBAA literal in Zone B',
      relPath: 'apps/tv-shell/src/components/RgbaLeak.tsx',
      code: `export const BAD = 0xff0000ff;`,
      expectedRule: '[token/rgba-int]',
    },
    {
      id: 'hardcoded rgba() literal in Zone A1',
      relPath: 'packages/ui-kit/src/composites/FnLeak.tsx',
      code: `export const BAD = 'rgba(255, 0, 0, 0.5)';`,
      expectedRule: '[token/color-fn]',
    },
    {
      id: '1px border splitter in Zone A1',
      relPath: 'packages/ui-kit/src/composites/Splitter.tsx',
      code: `export const style = { borderWidth: 1 };`,
      expectedRule: '[surface/splitter]',
    },
    {
      id: 'provider token in ui-kit',
      relPath: 'packages/ui-kit/src/composites/ProviderLeak.tsx',
      code: `export const TITLE = 'Watch on YouTube';`,
      expectedRule: '[kill-list/provider]',
    },
    {
      id: 'Unicode dingbat in Zone A1',
      relPath: 'packages/ui-kit/src/composites/DingbatLeak.tsx',
      code: `export const ARROW = 'Next →';`,
      expectedRule: '[kill-list/dingbat]',
    },
    {
      id: 'retired NavigationRail sidebar reference',
      relPath: 'packages/ui-kit/src/templates/OldTemplate.tsx',
      code: `export const x = NavigationRail;`,
      expectedRule: '[kill-list/legacy]',
    },
    {
      id: 'production module importing test harness',
      relPath: 'packages/ui-kit/src/composites/TestLeak.tsx',
      code: `import { renderSemanticTree } from '../testing/index.js'; export const x = renderSemanticTree;`,
      expectedRule: '[dag/test-import]',
    },
    {
      id: 'Zone B importing legacy local theme wrapper',
      relPath: 'apps/tv-shell/src/components/ThemeLeak.tsx',
      code: `import { COLORS } from '../theme.js'; export const x = COLORS;`,
      expectedRule: '[kill-list/wrapper]',
    },
  ];

  it.each(NEGATIVE_FIXTURES)('rejects $id', (fixture) => {
    const violations: string[] = lintSource(fixture.relPath, fixture.code);
    expect(violations.length).toBeGreaterThan(0);
    expect(violations.some((v) => v.includes(fixture.expectedRule))).toBe(true);
  });
});
