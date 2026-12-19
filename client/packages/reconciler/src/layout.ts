import type { TextStyle } from '@tvos/protocol';
import {
  computeLineHeight,
  defaultMeasureTextWidth,
  layoutTextLines,
  type FontWeight,
  type TextWidthMeasurer
} from './text-layout.js';

export interface LayoutBox {
  x: number;
  y: number;
  width: number;
  height: number;
  visible: boolean;
}

export interface LayoutNodeInput {
  id: number;
  type: 'root' | 'view' | 'text' | 'image';
  style: TextStyle;
  text?: string;
  maxLines?: number;
  children: number[];
}

function resolveLength(
  value: number | `${number}%` | undefined,
  parentSize: number
): number | undefined {
  if (typeof value === 'number') {
    return Number.isFinite(value) ? value : undefined;
  }
  if (typeof value === 'string' && value.endsWith('%')) {
    const pct = Number.parseFloat(value.slice(0, -1));
    if (Number.isFinite(pct)) {
      return (pct / 100) * parentSize;
    }
  }
  return undefined;
}

function getPadding(style: TextStyle): {
  top: number;
  right: number;
  bottom: number;
  left: number;
} {
  const base = typeof style.padding === 'number' ? style.padding : 0;
  const h =
    typeof style.paddingHorizontal === 'number' ? style.paddingHorizontal : base;
  const v =
    typeof style.paddingVertical === 'number' ? style.paddingVertical : base;
  return { top: v, right: h, bottom: v, left: h };
}

function isHidden(node: LayoutNodeInput | undefined): boolean {
  return !node || node.style.display === 'none';
}

function markSubtreeHidden(
  nodeId: number,
  nodes: ReadonlyMap<number, LayoutNodeInput>,
  boxes: Map<number, LayoutBox>
): void {
  const node = nodes.get(nodeId);
  boxes.set(nodeId, { x: 0, y: 0, width: 0, height: 0, visible: false });
  if (!node) {
    return;
  }
  for (let i = 0; i < node.children.length; i += 1) {
    markSubtreeHidden(node.children[i], nodes, boxes);
  }
}

function measureIntrinsicSize(
  nodeId: number,
  availWidth: number,
  availHeight: number,
  nodes: ReadonlyMap<number, LayoutNodeInput>,
  measureWidth: TextWidthMeasurer
): { width: number; height: number } {
  const node = nodes.get(nodeId);
  if (!node || node.style.display === 'none') {
    return { width: 0, height: 0 };
  }

  const style = node.style;
  const pad = getPadding(style);
  const explicitW = resolveLength(style.width, availWidth);
  const explicitH = resolveLength(style.height, availHeight);

  if (explicitW !== undefined && explicitH !== undefined) {
    return { width: Math.max(0, explicitW), height: Math.max(0, explicitH) };
  }

  if (node.type === 'text') {
    const fontSize = typeof style.fontSize === 'number' ? style.fontSize : 24;
    const fontWeight: FontWeight = style.fontWeight ?? 400;
    const maxLines = typeof node.maxLines === 'number' ? node.maxLines : 0;
    const text = node.text ?? '';
    const lineHeight = computeLineHeight(fontSize);

    const maxContentW =
      explicitW !== undefined
        ? Math.max(0, explicitW - pad.left - pad.right)
        : Number.isFinite(availWidth)
          ? Math.max(0, availWidth - pad.left - pad.right)
          : Infinity;

    let measuredW = 0;
    let lines: string[];
    if (explicitW === undefined && !Number.isFinite(availWidth)) {
      const paragraphs = text ? text.split(/\r?\n/) : [];
      lines =
        maxLines > 0 && paragraphs.length > maxLines
          ? paragraphs.slice(0, maxLines)
          : paragraphs;
      for (let i = 0; i < lines.length; i += 1) {
        measuredW = Math.max(
          measuredW,
          measureWidth(lines[i], fontSize, fontWeight)
        );
      }
    } else {
      lines = layoutTextLines(
        text,
        maxContentW,
        maxLines,
        fontSize,
        fontWeight,
        measureWidth
      );
      for (let i = 0; i < lines.length; i += 1) {
        measuredW = Math.max(
          measuredW,
          measureWidth(lines[i], fontSize, fontWeight)
        );
      }
    }

    const lineCount = Math.max(lines.length, text.length > 0 ? 1 : 0);
    const width =
      explicitW !== undefined
        ? Math.max(0, explicitW)
        : Math.min(
            Number.isFinite(availWidth) ? availWidth : Infinity,
            Math.ceil(measuredW) + pad.left + pad.right
          );
    const height =
      explicitH !== undefined
        ? Math.max(0, explicitH)
        : lineCount * lineHeight + pad.top + pad.bottom;
    return { width, height };
  }

  if (node.type === 'image') {
    return {
      width: Math.max(0, explicitW ?? 0),
      height: Math.max(0, explicitH ?? 0)
    };
  }

  const direction = style.flexDirection ?? 'column';
  const gap = typeof style.gap === 'number' ? Math.max(0, style.gap) : 0;
  const innerAvailW =
    explicitW !== undefined
      ? Math.max(0, explicitW - pad.left - pad.right)
      : Number.isFinite(availWidth)
        ? Math.max(0, availWidth - pad.left - pad.right)
        : Infinity;
  const innerAvailH =
    explicitH !== undefined
      ? Math.max(0, explicitH - pad.top - pad.bottom)
      : Number.isFinite(availHeight)
        ? Math.max(0, availHeight - pad.top - pad.bottom)
        : Infinity;

  let mainSum = 0;
  let crossMax = 0;
  let relCount = 0;

  for (let i = 0; i < node.children.length; i += 1) {
    const childId = node.children[i];
    const child = nodes.get(childId);
    if (isHidden(child) || child!.style.position === 'absolute') {
      continue;
    }
    const childSize = measureIntrinsicSize(
      childId,
      innerAvailW,
      innerAvailH,
      nodes,
      measureWidth
    );
    relCount += 1;
    if (direction === 'row') {
      mainSum += childSize.width;
      crossMax = Math.max(crossMax, childSize.height);
    } else {
      mainSum += childSize.height;
      crossMax = Math.max(crossMax, childSize.width);
    }
  }

  if (relCount > 1) {
    mainSum += gap * (relCount - 1);
  }

  const autoW =
    direction === 'row'
      ? mainSum + pad.left + pad.right
      : crossMax + pad.left + pad.right;
  const autoH =
    direction === 'row'
      ? crossMax + pad.top + pad.bottom
      : mainSum + pad.top + pad.bottom;

  return {
    width: Math.max(0, explicitW ?? autoW),
    height: Math.max(0, explicitH ?? autoH)
  };
}

function layoutNode(
  nodeId: number,
  x: number,
  y: number,
  width: number,
  height: number,
  nodes: ReadonlyMap<number, LayoutNodeInput>,
  boxes: Map<number, LayoutBox>,
  measureWidth: TextWidthMeasurer
): void {
  const node = nodes.get(nodeId);
  if (!node || node.style.display === 'none') {
    markSubtreeHidden(nodeId, nodes, boxes);
    return;
  }

  const safeW = Math.max(0, width);
  const safeH = Math.max(0, height);
  boxes.set(nodeId, { x, y, width: safeW, height: safeH, visible: true });

  if (node.children.length === 0) {
    return;
  }

  const style = node.style;
  const pad = getPadding(style);
  const innerX = x + pad.left;
  const innerY = y + pad.top;
  const innerW = Math.max(0, safeW - pad.left - pad.right);
  const innerH = Math.max(0, safeH - pad.top - pad.bottom);

  const direction = style.flexDirection ?? 'column';
  const isRow = direction === 'row';
  const innerMain = isRow ? innerW : innerH;
  const innerCross = isRow ? innerH : innerW;
  const justifyContent = style.justifyContent ?? 'flex-start';
  const alignItems = style.alignItems ?? 'stretch';
  const gap = typeof style.gap === 'number' ? Math.max(0, style.gap) : 0;

  interface FlowItem {
    id: number;
    node: LayoutNodeInput;
    baseMain: number;
    mainSize: number;
    crossSize: number;
    flexGrow: number;
    flexShrink: number;
    explicitCross: number | undefined;
  }

  const flowItems: FlowItem[] = [];
  const absoluteIds: number[] = [];

  for (let i = 0; i < node.children.length; i += 1) {
    const childId = node.children[i];
    const child = nodes.get(childId);
    if (!child || child.style.display === 'none') {
      markSubtreeHidden(childId, nodes, boxes);
      continue;
    }
    if (child.style.position === 'absolute') {
      absoluteIds.push(childId);
      continue;
    }

    const cs = child.style;
    const flexGrow = typeof cs.flexGrow === 'number' && cs.flexGrow > 0 ? cs.flexGrow : 0;
    const flexShrink =
      typeof cs.flexShrink === 'number' && cs.flexShrink >= 0 ? cs.flexShrink : 0;

    const explicitW = resolveLength(cs.width, innerW);
    const explicitH = resolveLength(cs.height, innerH);
    const explicitMain = isRow ? explicitW : explicitH;
    const explicitCross = isRow ? explicitH : explicitW;

    let baseMain: number;
    if (explicitMain !== undefined) {
      baseMain = Math.max(0, explicitMain);
    } else if (flexGrow > 0) {
      baseMain = 0;
    } else {
      const crossHint =
        explicitCross !== undefined
          ? Math.max(0, explicitCross)
          : alignItems === 'stretch'
            ? innerCross
            : innerCross;
      const intrinsic = measureIntrinsicSize(
        childId,
        isRow ? innerW : crossHint,
        isRow ? crossHint : innerH,
        nodes,
        measureWidth
      );
      baseMain = isRow ? intrinsic.width : intrinsic.height;
    }

    flowItems.push({
      id: childId,
      node: child,
      baseMain,
      mainSize: baseMain,
      crossSize: explicitCross ?? 0,
      flexGrow,
      flexShrink,
      explicitCross
    });
  }

  // Distribute remaining main-axis space (flexGrow / flexShrink)
  const totalBaseMain = flowItems.reduce((sum, item) => sum + item.baseMain, 0);
  const totalGap = flowItems.length > 1 ? gap * (flowItems.length - 1) : 0;
  const freeMain = innerMain - totalBaseMain - totalGap;

  if (freeMain > 0) {
    const totalGrow = flowItems.reduce((sum, item) => sum + item.flexGrow, 0);
    if (totalGrow > 0) {
      for (let i = 0; i < flowItems.length; i += 1) {
        const item = flowItems[i];
        if (item.flexGrow > 0) {
          item.mainSize = item.baseMain + (freeMain * item.flexGrow) / totalGrow;
        }
      }
    }
  } else if (freeMain < 0) {
    const overflow = -freeMain;
    const totalWeightedShrink = flowItems.reduce(
      (sum, item) => sum + item.flexShrink * Math.max(1, item.baseMain),
      0
    );
    if (totalWeightedShrink > 0) {
      for (let i = 0; i < flowItems.length; i += 1) {
        const item = flowItems[i];
        if (item.flexShrink > 0) {
          const weight = item.flexShrink * Math.max(1, item.baseMain);
          const reduction = (overflow * weight) / totalWeightedShrink;
          item.mainSize = Math.max(0, item.baseMain - reduction);
        }
      }
    }
  }

  // Resolve cross sizes (including text/intrinsic re-measure at final mainSize)
  for (let i = 0; i < flowItems.length; i += 1) {
    const item = flowItems[i];
    if (item.explicitCross !== undefined) {
      item.crossSize = Math.max(0, item.explicitCross);
    } else if (alignItems === 'stretch') {
      item.crossSize = innerCross;
    } else {
      const intrinsic = measureIntrinsicSize(
        item.id,
        isRow ? item.mainSize : innerW,
        isRow ? innerH : item.mainSize,
        nodes,
        measureWidth
      );
      item.crossSize = isRow ? intrinsic.height : intrinsic.width;
    }

    // If main size was auto and cross size stretched/changed for text, refine main size
    const cs = item.node.style;
    const explicitMain = isRow
      ? resolveLength(cs.width, innerW)
      : resolveLength(cs.height, innerH);
    if (explicitMain === undefined && item.flexGrow === 0 && item.node.type === 'text') {
      const refined = measureIntrinsicSize(
        item.id,
        isRow ? item.mainSize : item.crossSize,
        isRow ? item.crossSize : item.mainSize,
        nodes,
        measureWidth
      );
      item.mainSize = isRow ? refined.width : refined.height;
    }
  }

  // Compute main-axis starting offset and inter-item step
  const sumMain = flowItems.reduce((sum, item) => sum + item.mainSize, 0);
  const usedWithMinGap = sumMain + totalGap;
  let mainCursor = 0;
  let stepGap = gap;

  if (justifyContent === 'center') {
    mainCursor = (innerMain - usedWithMinGap) / 2;
  } else if (justifyContent === 'flex-end') {
    mainCursor = innerMain - usedWithMinGap;
  } else if (justifyContent === 'space-between') {
    mainCursor = 0;
    if (flowItems.length > 1) {
      stepGap = Math.max(gap, (innerMain - sumMain) / (flowItems.length - 1));
    }
  }

  for (let i = 0; i < flowItems.length; i += 1) {
    const item = flowItems[i];
    let crossOffset = 0;
    if (alignItems === 'center') {
      crossOffset = (innerCross - item.crossSize) / 2;
    } else if (alignItems === 'flex-end') {
      crossOffset = innerCross - item.crossSize;
    }

    const cs = item.node.style;
    const relDx =
      typeof cs.left === 'number'
        ? cs.left
        : typeof cs.right === 'number'
          ? -cs.right
          : 0;
    const relDy =
      typeof cs.top === 'number'
        ? cs.top
        : typeof cs.bottom === 'number'
          ? -cs.bottom
          : 0;

    const childX = (isRow ? innerX + mainCursor : innerX + crossOffset) + relDx;
    const childY = (isRow ? innerY + crossOffset : innerY + mainCursor) + relDy;
    const childW = isRow ? item.mainSize : item.crossSize;
    const childH = isRow ? item.crossSize : item.mainSize;

    layoutNode(
      item.id,
      childX,
      childY,
      childW,
      childH,
      nodes,
      boxes,
      measureWidth
    );

    mainCursor += item.mainSize + stepGap;
  }

  // Position absolute children relative to parent's box
  for (let i = 0; i < absoluteIds.length; i += 1) {
    const absId = absoluteIds[i];
    const absNode = nodes.get(absId)!;
    const cs = absNode.style;

    const explicitW = resolveLength(cs.width, safeW);
    const explicitH = resolveLength(cs.height, safeH);

    let absW: number;
    if (explicitW !== undefined) {
      absW = Math.max(0, explicitW);
    } else if (typeof cs.left === 'number' && typeof cs.right === 'number') {
      absW = Math.max(0, safeW - cs.left - cs.right);
    } else {
      absW = measureIntrinsicSize(
        absId,
        safeW,
        safeH,
        nodes,
        measureWidth
      ).width;
    }

    let absH: number;
    if (explicitH !== undefined) {
      absH = Math.max(0, explicitH);
    } else if (typeof cs.top === 'number' && typeof cs.bottom === 'number') {
      absH = Math.max(0, safeH - cs.top - cs.bottom);
    } else {
      absH = measureIntrinsicSize(
        absId,
        absW,
        safeH,
        nodes,
        measureWidth
      ).height;
    }

    const absX =
      typeof cs.left === 'number'
        ? x + cs.left
        : typeof cs.right === 'number'
          ? x + safeW - cs.right - absW
          : x + pad.left;

    const absY =
      typeof cs.top === 'number'
        ? y + cs.top
        : typeof cs.bottom === 'number'
          ? y + safeH - cs.bottom - absH
          : y + pad.top;

    layoutNode(absId, absX, absY, absW, absH, nodes, boxes, measureWidth);
  }
}

export function computeLayout(
  nodes: ReadonlyMap<number, LayoutNodeInput>,
  rootId = 0,
  viewportWidth = 1920,
  viewportHeight = 1080,
  measureWidth: TextWidthMeasurer = defaultMeasureTextWidth
): Map<number, LayoutBox> {
  const boxes = new Map<number, LayoutBox>();
  const root = nodes.get(rootId);
  if (!root) {
    return boxes;
  }

  const rootW = resolveLength(root.style.width, viewportWidth) ?? viewportWidth;
  const rootH = resolveLength(root.style.height, viewportHeight) ?? viewportHeight;
  layoutNode(rootId, 0, 0, rootW, rootH, nodes, boxes, measureWidth);
  return boxes;
}

export class DirtyLayoutCache {
  private dirty = true;
  private passCount = 0;
  private boxes = new Map<number, LayoutBox>();

  markDirty(): void {
    this.dirty = true;
  }

  isDirty(): boolean {
    return this.dirty;
  }

  getPassCount(): number {
    return this.passCount;
  }

  getBoxes(): ReadonlyMap<number, LayoutBox> {
    return this.boxes;
  }

  ensureLayout(
    nodes: ReadonlyMap<number, LayoutNodeInput>,
    rootId = 0,
    viewportWidth = 1920,
    viewportHeight = 1080,
    measureWidth: TextWidthMeasurer = defaultMeasureTextWidth
  ): ReadonlyMap<number, LayoutBox> {
    if (!this.dirty) {
      return this.boxes;
    }
    this.boxes = computeLayout(
      nodes,
      rootId,
      viewportWidth,
      viewportHeight,
      measureWidth
    );
    this.dirty = false;
    this.passCount += 1;
    return this.boxes;
  }
}
