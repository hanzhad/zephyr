import type { ReactElement } from 'react';
import { mountTvApp, type MountedTvApp } from '@tvos/reconciler';
import type { SceneOp, TextStyle, TvOsHostBridge } from '@tvos/protocol';
import { DARK_PALETTE, LIGHT_PALETTE, RADII } from '../tokens.js';

export interface SemanticNode {
  id: number;
  type: 'root' | 'view' | 'text' | 'image';
  style: TextStyle;
  text?: string;
  src?: string;
  maxLines?: number;
  children: number[];
  parentId: number | null;
}

export interface SemanticTree {
  rootId: 0;
  nodes: Map<number, SemanticNode>;
  ops: SceneOp[];
  elapsedMs: number;
  getTexts(): string[];
  getImages(): Array<{ id: number; src: string; isDataSvg: boolean }>;
  toSnapshot(): string;
  update(element: ReactElement): void;
  unmount(): void;
}

function applySceneOps(nodes: Map<number, SemanticNode>, batch: SceneOp[]): void {
  for (let i = 0; i < batch.length; i += 1) {
    const op = batch[i];
    switch (op[0]) {
      case 1: {
        // CREATE_VIEW
        nodes.set(op[1], {
          id: op[1],
          type: 'view',
          style: { ...op[2] },
          children: [],
          parentId: null,
        });
        break;
      }
      case 2: {
        // CREATE_TEXT
        nodes.set(op[1], {
          id: op[1],
          type: 'text',
          text: op[2],
          style: { ...op[3] },
          maxLines: op[4],
          children: [],
          parentId: null,
        });
        break;
      }
      case 3: {
        // CREATE_IMAGE
        nodes.set(op[1], {
          id: op[1],
          type: 'image',
          src: op[2],
          style: { ...op[3] },
          children: [],
          parentId: null,
        });
        break;
      }
      case 4: {
        // UPDATE_STYLE
        const node = nodes.get(op[1]);
        if (node) {
          node.style = { ...node.style, ...op[2] };
        }
        break;
      }
      case 5: {
        // UPDATE_TEXT
        const node = nodes.get(op[1]);
        if (node) {
          node.text = op[2];
        }
        break;
      }
      case 6: {
        // UPDATE_IMAGE
        const node = nodes.get(op[1]);
        if (node) {
          node.src = op[2];
        }
        break;
      }
      case 7: {
        // APPEND_CHILD
        const parent = nodes.get(op[1]);
        const child = nodes.get(op[2]);
        if (parent && child) {
          if (child.parentId !== null) {
            const prev = nodes.get(child.parentId);
            if (prev) {
              const idx = prev.children.indexOf(child.id);
              if (idx !== -1) prev.children.splice(idx, 1);
            }
          }
          child.parentId = parent.id;
          parent.children.push(child.id);
        }
        break;
      }
      case 8: {
        // INSERT_BEFORE
        const parent = nodes.get(op[1]);
        const child = nodes.get(op[2]);
        if (parent && child) {
          if (child.parentId !== null) {
            const prev = nodes.get(child.parentId);
            if (prev) {
              const idx = prev.children.indexOf(child.id);
              if (idx !== -1) prev.children.splice(idx, 1);
            }
          }
          child.parentId = parent.id;
          const beforeIdx = parent.children.indexOf(op[3]);
          if (beforeIdx === -1) {
            parent.children.push(child.id);
          } else {
            parent.children.splice(beforeIdx, 0, child.id);
          }
        }
        break;
      }
      case 9: {
        // REMOVE_CHILD
        const parent = nodes.get(op[1]);
        const child = nodes.get(op[2]);
        if (parent) {
          const idx = parent.children.indexOf(op[2]);
          if (idx !== -1) parent.children.splice(idx, 1);
        }
        if (child && child.parentId === op[1]) {
          child.parentId = null;
        }
        break;
      }
      case 10: {
        // DESTROY_NODE
        nodes.delete(op[1]);
        break;
      }
      default:
        break;
    }
  }
}

function collectVisibleNodeIds(
  nodes: Map<number, SemanticNode>,
  id: number,
  out: number[]
): void {
  const node = nodes.get(id);
  if (!node || node.style.display === 'none') {
    return;
  }
  out.push(id);
  for (let i = 0; i < node.children.length; i += 1) {
    collectVisibleNodeIds(nodes, node.children[i], out);
  }
}

/**
 * Renders any @tvos/reconciler React tree strictly in-memory (< 5 ms, zero DOM/browser)
 * and returns a queryable SemanticTree for fast Wave 1/2/3 parity assertions.
 */
export function renderSemanticTree(element: ReactElement): SemanticTree {
  const nodes = new Map<number, SemanticNode>([
    [
      0,
      {
        id: 0,
        type: 'root',
        style: {},
        children: [],
        parentId: null,
      },
    ],
  ]);
  const ops: SceneOp[] = [];

  const bridge: TvOsHostBridge = {
    flushOps(batch: SceneOp[]) {
      ops.push(...batch);
      applySceneOps(nodes, batch);
    },
    sendCommand() {},
    onEvent() {
      return () => {};
    },
  };

  const t0 = performance.now();
  const mounted: MountedTvApp = mountTvApp(element, bridge);
  const elapsedMs = performance.now() - t0;

  const tree: SemanticTree = {
    rootId: 0,
    nodes,
    ops,
    elapsedMs,
    getTexts(): string[] {
      const visible: number[] = [];
      collectVisibleNodeIds(nodes, 0, visible);
      const out: string[] = [];
      for (const id of visible) {
        const n = nodes.get(id);
        if (n && n.type === 'text' && typeof n.text === 'string' && n.text.length > 0) {
          out.push(n.text);
        }
      }
      return out;
    },
    getImages(): Array<{ id: number; src: string; isDataSvg: boolean }> {
      const visible: number[] = [];
      collectVisibleNodeIds(nodes, 0, visible);
      const out: Array<{ id: number; src: string; isDataSvg: boolean }> = [];
      for (const id of visible) {
        const n = nodes.get(id);
        if (n && n.type === 'image') {
          const src = n.src ?? '';
          out.push({
            id: n.id,
            src,
            isDataSvg: src.startsWith('data:image/svg+xml'),
          });
        }
      }
      return out;
    },
    toSnapshot(): string {
      return formatSemanticSnapshot(tree);
    },
    update(nextElement: ReactElement): void {
      const u0 = performance.now();
      mounted.update(nextElement);
      tree.elapsedMs = performance.now() - u0;
    },
    unmount(): void {
      mounted.unmount();
    },
  };

  return tree;
}

/**
 * Counts visible nodes carrying a D-Pad focus halo (borderWidth >= 3 and scale > 1).
 */
export function countFocusedNodes(tree: SemanticTree): number {
  const visible: number[] = [];
  collectVisibleNodeIds(tree.nodes, 0, visible);
  let count = 0;
  for (const id of visible) {
    const n = tree.nodes.get(id);
    if (
      n &&
      n.type === 'view' &&
      (n.style.borderWidth ?? 0) >= 3 &&
      (n.style.scale ?? 1) > 1
    ) {
      count += 1;
    }
  }
  return count;
}

const PRIMARY_CTA_FILLS = new Set<number>([
  LIGHT_PALETTE.glassSolid,
  LIGHT_PALETTE.primary,
  DARK_PALETTE.glassSolid,
  DARK_PALETTE.primary,
]);

/**
 * Counts visible Primary CTA buttons rendered by BaseButton variant="primary".
 * Distinguishes Primary CTA pills (height 42..64, pill radius, solid primary/white fill, centered row)
 * from tonal/secondary buttons, status pills, and text inputs.
 */
export function countPrimaryCtas(tree: SemanticTree): number {
  const visible: number[] = [];
  collectVisibleNodeIds(tree.nodes, 0, visible);
  let count = 0;
  for (const id of visible) {
    const n = tree.nodes.get(id);
    if (!n || n.type !== 'view') continue;
    const h = typeof n.style.height === 'number' ? n.style.height : 0;
    const r = n.style.borderRadius ?? 0;
    const bg = n.style.backgroundColor ?? 0;
    const isCenteredRow =
      n.style.flexDirection === 'row' &&
      n.style.alignItems === 'center' &&
      n.style.justifyContent === 'center';
    const isPrimaryPill =
      isCenteredRow &&
      h >= 42 &&
      h <= 64 &&
      r >= RADII.md &&
      PRIMARY_CTA_FILLS.has(bg) &&
      (n.style.borderWidth ?? 0) !== 2; // excludes BaseInput & tonal specular buttons
    if (isPrimaryPill) {
      count += 1;
    }
  }
  return count;
}

const DINGBAT_RX = /[\u2190-\u2BFF]/;
const PLACEHOLDER_SLOP_RX = /\bDEMO\b|\/tmp\/[^\s]*nonexistent/i;

export interface ForbiddenTokenOptions {
  extraPatterns?: readonly RegExp[];
}

/**
 * Scans all visible rendered text nodes for dingbats (U+2190..U+2BFF),
 * placeholder slop (DEMO, /tmp/*nonexistent*), and optional caller-supplied patterns.
 */
export function findForbiddenTokens(
  tree: SemanticTree,
  options: ForbiddenTokenOptions = {}
): string[] {
  const texts = tree.getTexts();
  const hits: string[] = [];

  for (let i = 0; i < texts.length; i += 1) {
    const t = texts[i];
    if (DINGBAT_RX.test(t)) {
      hits.push(`dingbat in text: "${t}"`);
    }
    if (PLACEHOLDER_SLOP_RX.test(t)) {
      hits.push(`placeholder slop in text: "${t}"`);
    }
    if (options.extraPatterns) {
      for (const rx of options.extraPatterns) {
        if (rx.test(t)) {
          hits.push(`forbidden pattern ${rx.source} in text: "${t}"`);
        }
      }
    }
  }

  return hits;
}

export interface LoadingSettlingEmptyState {
  loading: boolean;
  settling: boolean;
  itemCount: number;
  emptyTitle?: string;
}

/**
 * Verifies loading / settling / empty-state gating invariants:
 * - settling === true: zero non-SVG content <Image> mounts, no EmptyState text
 * - loading && itemCount === 0: no EmptyState text
 * - !loading && !settling && itemCount === 0: EmptyState title is visible
 */
export function checkLoadingSettlingEmpty(
  tree: SemanticTree,
  state: LoadingSettlingEmptyState
): string[] {
  const errors: string[] = [];
  const texts = tree.getTexts();
  const images = tree.getImages();
  const nonIconImages = images.filter((img) => !img.isDataSvg);

  if (state.settling) {
    if (nonIconImages.length > 0) {
      errors.push(
        `settling=true must mount 0 content images, found ${nonIconImages.length}`
      );
    }
    if (state.emptyTitle && texts.includes(state.emptyTitle)) {
      errors.push(
        `settling=true must not render EmptyState ("${state.emptyTitle}")`
      );
    }
  }

  if (state.loading && state.itemCount === 0 && state.emptyTitle) {
    if (texts.includes(state.emptyTitle)) {
      errors.push(
        `loading=true must not render EmptyState ("${state.emptyTitle}")`
      );
    }
  }

  if (!state.loading && !state.settling && state.itemCount === 0 && state.emptyTitle) {
    if (!texts.includes(state.emptyTitle)) {
      errors.push(
        `empty state must render "${state.emptyTitle}", got [${texts.join(', ')}]`
      );
    }
  }

  return errors;
}

/**
 * Verifies modal header & CTA contract:
 * - title and subtitle present as visible text
 * - vector close icon ('M6 6l12 12') present in SVG data URI
 * - at most 1 Primary CTA
 */
export function checkModalContract(
  tree: SemanticTree,
  expected: { title: string; subtitle: string }
): string[] {
  const errors: string[] = [];
  const texts = tree.getTexts();
  const images = tree.getImages();

  if (!texts.includes(expected.title)) {
    errors.push(`modal missing title "${expected.title}"`);
  }
  if (!texts.includes(expected.subtitle)) {
    errors.push(`modal missing subtitle "${expected.subtitle}"`);
  }
  const hasCloseSvg = images.some(
    (img) => img.isDataSvg && decodeURIComponent(img.src).includes('M6 6l12 12')
  );
  if (!hasCloseSvg) {
    errors.push('modal missing vector close (×) icon');
  }
  const primaryCount = countPrimaryCtas(tree);
  if (primaryCount > 1) {
    errors.push(`modal renders ${primaryCount} Primary CTAs (max 1 allowed)`);
  }
  return errors;
}

/**
 * Formats a compact deterministic semantic text snapshot of the in-memory scene tree.
 */
export function formatSemanticSnapshot(tree: SemanticTree): string {
  const lines: string[] = [];

  function visit(id: number, depth: number): void {
    const node = tree.nodes.get(id);
    if (!node || node.style.display === 'none') return;
    const indent = '  '.repeat(depth);

    if (node.type === 'root') {
      for (const childId of node.children) {
        visit(childId, 0);
      }
      return;
    }

    if (node.type === 'text') {
      lines.push(`${indent}Text("${node.text ?? ''}")`);
      return;
    }

    if (node.type === 'image') {
      const kind = node.src?.startsWith('data:image/svg+xml')
        ? 'svg'
        : node.src
          ? `uri:${node.src}`
          : 'empty';
      lines.push(`${indent}Image(${kind})`);
      return;
    }

    const flags: string[] = [];
    if ((node.style.borderWidth ?? 0) >= 3 && (node.style.scale ?? 1) > 1) {
      flags.push('focused');
    }
    if (node.style.flexDirection) {
      flags.push(node.style.flexDirection);
    }
    const header =
      flags.length > 0 ? `${indent}View[${flags.join(',')}]` : `${indent}View`;
    if (node.children.length > 0 || flags.includes('focused')) {
      lines.push(header);
      for (const childId of node.children) {
        visit(childId, depth + 1);
      }
    }
  }

  visit(0, 0);
  return lines.join('\n');
}
