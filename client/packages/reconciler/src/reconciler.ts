import ReactReconciler from 'react-reconciler';
import { DefaultEventPriority, LegacyRoot } from 'react-reconciler/constants';
import type { ReactElement } from 'react';
import type { SceneOp, TextStyle, TvOsHostBridge, ViewStyle } from '@tvos/protocol';

export type HostElementType = 'tv-view' | 'tv-text' | 'tv-image';

export interface HostProps {
  style?: ViewStyle | TextStyle;
  maxLines?: number;
  src?: string;
  resizeMode?: 'cover' | 'contain' | 'stretch';
  children?: unknown;
}

export interface TextLeafNode {
  kind: 'text-leaf';
  text: string;
  parent: HostNode | TvContainer | null;
}

export interface HostNode {
  kind: 'host';
  id: number;
  type: HostElementType;
  props: HostProps;
  children: Array<HostNode | TextLeafNode>;
  parent: HostNode | TvContainer | null;
  container: TvContainer;
  destroyed: boolean;
}

export interface TvContainer {
  rootId: 0;
  bridge: TvOsHostBridge;
  pendingOps: SceneOp[];
  children: HostNode[];
  nextId: number;
  detachFlushScheduled: boolean;
}

interface UpdatePayload {
  stylePatch?: Partial<TextStyle>;
  src?: string;
}

type TimeoutHandle = ReturnType<typeof setTimeout>;
type NoTimeout = -1;

function cloneStyle(style: ViewStyle | TextStyle | undefined): ViewStyle | TextStyle {
  return style ? { ...style } : {};
}

function diffStyle(
  oldStyle: Partial<TextStyle> | undefined,
  newStyle: Partial<TextStyle> | undefined
): Partial<TextStyle> | null {
  const prev = oldStyle ?? {};
  const next = newStyle ?? {};
  if (prev === next) {
    return null;
  }

  const patch: Record<string, unknown> = {};
  let changed = false;

  const nextKeys = Object.keys(next) as Array<keyof TextStyle>;
  for (let i = 0; i < nextKeys.length; i += 1) {
    const key = nextKeys[i];
    if (!Object.is(prev[key], next[key])) {
      patch[key] = next[key];
      changed = true;
    }
  }

  const prevKeys = Object.keys(prev) as Array<keyof TextStyle>;
  for (let i = 0; i < prevKeys.length; i += 1) {
    const key = prevKeys[i];
    if (prev[key] !== undefined && !(key in next)) {
      patch[key] = undefined;
      changed = true;
    }
  }

  return changed ? (patch as Partial<TextStyle>) : null;
}

function getJoinedText(node: HostNode): string {
  let out = '';
  for (let i = 0; i < node.children.length; i += 1) {
    const child = node.children[i];
    if (child.kind === 'text-leaf') {
      out += child.text;
    }
  }
  return out;
}

function syncTextParentOp(parent: HostNode, allowPatchCreateOp: boolean): void {
  if (parent.type !== 'tv-text') {
    return;
  }
  const joined = getJoinedText(parent);
  const ops = parent.container.pendingOps;

  if (allowPatchCreateOp) {
    for (let i = ops.length - 1; i >= 0; i -= 1) {
      const op = ops[i];
      if (op[0] === 2 && op[1] === parent.id) {
        op[2] = joined;
        return;
      }
    }
  }

  for (let i = ops.length - 1; i >= 0; i -= 1) {
    const op = ops[i];
    if (op[0] === 5 && op[1] === parent.id) {
      op[2] = joined;
      return;
    }
    if (op[1] === parent.id) {
      break;
    }
  }

  ops.push([5, parent.id, joined]);
}

function detachFromCurrentParent(child: HostNode | TextLeafNode): void {
  const prevParent = child.parent;
  if (!prevParent) {
    return;
  }
  if ('kind' in prevParent && prevParent.kind === 'host') {
    const idx = prevParent.children.indexOf(child);
    if (idx !== -1) {
      prevParent.children.splice(idx, 1);
    }
  } else if ('rootId' in prevParent && child.kind === 'host') {
    const idx = prevParent.children.indexOf(child);
    if (idx !== -1) {
      prevParent.children.splice(idx, 1);
    }
  }
  child.parent = null;
}

function findNextHostSibling(
  children: Array<HostNode | TextLeafNode>,
  startIndex: number
): HostNode | null {
  for (let i = startIndex; i < children.length; i += 1) {
    const candidate = children[i];
    if (candidate.kind === 'host') {
      return candidate;
    }
  }
  return null;
}

export function flushPendingOps(container: TvContainer): void {
  if (container.pendingOps.length === 0) {
    return;
  }
  const batch = container.pendingOps.splice(0, container.pendingOps.length);
  container.bridge.flushOps(batch);
}

function schedulePostDetachFlush(container: TvContainer): void {
  if (container.detachFlushScheduled || container.pendingOps.length === 0) {
    return;
  }
  container.detachFlushScheduled = true;
  const run = () => {
    container.detachFlushScheduled = false;
    flushPendingOps(container);
  };
  if (typeof queueMicrotask === 'function') {
    queueMicrotask(run);
  } else {
    void Promise.resolve().then(run);
  }
}

function destroyHostSubtree(node: HostNode): void {
  for (let i = 0; i < node.children.length; i += 1) {
    const child = node.children[i];
    if (child.kind === 'host') {
      destroyHostSubtree(child);
    }
  }
  if (!node.destroyed) {
    node.destroyed = true;
    node.container.pendingOps.push([10, node.id]);
  }
}

const hostConfig: ReactReconciler.HostConfig<
  HostElementType,
  HostProps,
  TvContainer,
  HostNode,
  TextLeafNode,
  never,
  never,
  HostNode | TextLeafNode,
  null,
  UpdatePayload,
  never,
  TimeoutHandle,
  NoTimeout
> = {
  supportsMutation: true,
  supportsPersistence: false,
  supportsHydration: false,
  isPrimaryRenderer: true,
  warnsIfNotActing: false,

  noTimeout: -1,
  supportsMicrotasks: true,
  scheduleMicrotask(fn: () => unknown): void {
    if (typeof queueMicrotask === 'function') {
      queueMicrotask(fn);
    } else {
      void Promise.resolve().then(fn);
    }
  },
  scheduleTimeout(fn: (...args: unknown[]) => unknown, delay?: number): TimeoutHandle {
    return setTimeout(fn, delay);
  },
  cancelTimeout(id: TimeoutHandle): void {
    clearTimeout(id);
  },

  getRootHostContext(): null {
    return null;
  },
  getChildHostContext(parentHostContext: null): null {
    return parentHostContext;
  },
  getPublicInstance(instance: HostNode | TextLeafNode): HostNode | TextLeafNode {
    return instance;
  },

  prepareForCommit(): null {
    return null;
  },
  resetAfterCommit(containerInfo: TvContainer): void {
    flushPendingOps(containerInfo);
  },
  preparePortalMount(): void {},

  shouldSetTextContent(): boolean {
    return false;
  },

  createInstance(
    type: HostElementType,
    props: HostProps,
    rootContainer: TvContainer
  ): HostNode {
    const id = rootContainer.nextId;
    rootContainer.nextId += 1;

    const node: HostNode = {
      kind: 'host',
      id,
      type,
      props,
      children: [],
      parent: null,
      container: rootContainer,
      destroyed: false
    };

    if (type === 'tv-view') {
      rootContainer.pendingOps.push([1, id, cloneStyle(props.style)]);
    } else if (type === 'tv-text') {
      const maxLines = typeof props.maxLines === 'number' ? props.maxLines : 0;
      rootContainer.pendingOps.push([
        2,
        id,
        '',
        cloneStyle(props.style) as TextStyle,
        maxLines
      ]);
    } else if (type === 'tv-image') {
      const src = typeof props.src === 'string' ? props.src : '';
      rootContainer.pendingOps.push([3, id, src, cloneStyle(props.style)]);
    }

    return node;
  },

  createTextInstance(text: string): TextLeafNode {
    return {
      kind: 'text-leaf',
      text,
      parent: null
    };
  },

  appendInitialChild(parentInstance: HostNode, child: HostNode | TextLeafNode): void {
    if (child.kind === 'text-leaf') {
      child.parent = parentInstance;
      parentInstance.children.push(child);
      syncTextParentOp(parentInstance, true);
      return;
    }

    detachFromCurrentParent(child);
    child.parent = parentInstance;
    parentInstance.children.push(child);
    parentInstance.container.pendingOps.push([7, parentInstance.id, child.id]);
  },

  finalizeInitialChildren(): boolean {
    return false;
  },

  prepareUpdate(
    _instance: HostNode,
    type: HostElementType,
    oldProps: HostProps,
    newProps: HostProps
  ): UpdatePayload | null {
    const stylePatch = diffStyle(
      oldProps.style as Partial<TextStyle> | undefined,
      newProps.style as Partial<TextStyle> | undefined
    );
    const srcChanged =
      type === 'tv-image' && (oldProps.src ?? '') !== (newProps.src ?? '');

    if (!stylePatch && !srcChanged) {
      return null;
    }

    const payload: UpdatePayload = {};
    if (stylePatch) {
      payload.stylePatch = stylePatch;
    }
    if (srcChanged) {
      payload.src = typeof newProps.src === 'string' ? newProps.src : '';
    }
    return payload;
  },

  commitUpdate(
    instance: HostNode,
    updatePayload: UpdatePayload,
    _type: HostElementType,
    _prevProps: HostProps,
    nextProps: HostProps
  ): void {
    instance.props = nextProps;
    if (updatePayload.stylePatch) {
      instance.container.pendingOps.push([4, instance.id, updatePayload.stylePatch]);
    }
    if (updatePayload.src !== undefined) {
      instance.container.pendingOps.push([6, instance.id, updatePayload.src]);
    }
  },

  commitTextUpdate(
    textInstance: TextLeafNode,
    _oldText: string,
    newText: string
  ): void {
    textInstance.text = newText;
    if (textInstance.parent && 'kind' in textInstance.parent && textInstance.parent.kind === 'host') {
      syncTextParentOp(textInstance.parent, false);
    }
  },

  appendChild(parentInstance: HostNode, child: HostNode | TextLeafNode): void {
    detachFromCurrentParent(child);
    child.parent = parentInstance;
    parentInstance.children.push(child);

    if (child.kind === 'text-leaf') {
      syncTextParentOp(parentInstance, false);
      return;
    }

    parentInstance.container.pendingOps.push([7, parentInstance.id, child.id]);
  },

  appendChildToContainer(
    container: TvContainer,
    child: HostNode | TextLeafNode
  ): void {
    if (child.kind === 'text-leaf') {
      return;
    }
    detachFromCurrentParent(child);
    child.parent = container;
    container.children.push(child);
    container.pendingOps.push([7, container.rootId, child.id]);
  },

  insertBefore(
    parentInstance: HostNode,
    child: HostNode | TextLeafNode,
    beforeChild: HostNode | TextLeafNode
  ): void {
    detachFromCurrentParent(child);
    child.parent = parentInstance;

    const beforeIdx = parentInstance.children.indexOf(beforeChild);
    const insertIdx = beforeIdx === -1 ? parentInstance.children.length : beforeIdx;
    parentInstance.children.splice(insertIdx, 0, child);

    if (child.kind === 'text-leaf') {
      syncTextParentOp(parentInstance, false);
      return;
    }

    if (beforeChild.kind === 'host') {
      parentInstance.container.pendingOps.push([
        8,
        parentInstance.id,
        child.id,
        beforeChild.id
      ]);
      return;
    }

    const nextHost = findNextHostSibling(parentInstance.children, insertIdx + 1);
    if (nextHost) {
      parentInstance.container.pendingOps.push([
        8,
        parentInstance.id,
        child.id,
        nextHost.id
      ]);
    } else {
      parentInstance.container.pendingOps.push([7, parentInstance.id, child.id]);
    }
  },

  insertInContainerBefore(
    container: TvContainer,
    child: HostNode | TextLeafNode,
    beforeChild: HostNode | TextLeafNode
  ): void {
    if (child.kind === 'text-leaf') {
      return;
    }
    detachFromCurrentParent(child);
    child.parent = container;

    const beforeIdx =
      beforeChild.kind === 'host' ? container.children.indexOf(beforeChild) : -1;
    if (beforeIdx === -1) {
      container.children.push(child);
      container.pendingOps.push([7, container.rootId, child.id]);
    } else {
      container.children.splice(beforeIdx, 0, child);
      container.pendingOps.push([
        8,
        container.rootId,
        child.id,
        (beforeChild as HostNode).id
      ]);
    }
  },

  removeChild(parentInstance: HostNode, child: HostNode | TextLeafNode): void {
    const idx = parentInstance.children.indexOf(child);
    if (idx !== -1) {
      parentInstance.children.splice(idx, 1);
    }
    child.parent = null;

    if (child.kind === 'text-leaf') {
      syncTextParentOp(parentInstance, false);
      return;
    }

    // Emit ONLY REMOVE_CHILD (9) here so keyed reorders keep nodes alive.
    // DESTROY_NODE (10) is emitted in detachDeletedInstance on permanent unmount.
    parentInstance.container.pendingOps.push([9, parentInstance.id, child.id]);
  },

  removeChildFromContainer(
    container: TvContainer,
    child: HostNode | TextLeafNode
  ): void {
    if (child.kind === 'text-leaf') {
      return;
    }
    const idx = container.children.indexOf(child);
    if (idx !== -1) {
      container.children.splice(idx, 1);
    }
    child.parent = null;
    container.pendingOps.push([9, container.rootId, child.id]);
  },

  clearContainer(container: TvContainer): void {
    for (let i = container.children.length - 1; i >= 0; i -= 1) {
      const child = container.children[i];
      child.parent = null;
      container.pendingOps.push([9, container.rootId, child.id]);
    }
    container.children.length = 0;
  },

  resetTextContent(): void {},

  hideInstance(instance: HostNode): void {
    instance.container.pendingOps.push([4, instance.id, { display: 'none' }]);
  },

  unhideInstance(instance: HostNode, props: HostProps): void {
    const restoredDisplay = props.style?.display ?? 'flex';
    instance.container.pendingOps.push([4, instance.id, { display: restoredDisplay }]);
  },

  hideTextInstance(): void {},
  unhideTextInstance(): void {},

  getCurrentEventPriority() {
    return DefaultEventPriority;
  },
  getInstanceFromNode() {
    return null;
  },
  beforeActiveInstanceBlur(): void {},
  afterActiveInstanceBlur(): void {},
  prepareScopeUpdate(): void {},
  getInstanceFromScope() {
    return null;
  },

  detachDeletedInstance(node: HostNode): void {
    if (!node || node.kind !== 'host') {
      return;
    }
    const container = node.container;
    destroyHostSubtree(node);
    schedulePostDetachFlush(container);
  }
};

type ReconcilerCreator = typeof ReactReconciler;
const createReconcilerImpl =
  (ReactReconciler as unknown as { default?: ReconcilerCreator }).default ??
  ReactReconciler;

export const tvReconciler = createReconcilerImpl(hostConfig);

export function createTvReconciler() {
  return tvReconciler;
}

export interface MountedTvApp {
  update(element: ReactElement): void;
  unmount(): void;
}

export function mountTvApp(
  element: ReactElement,
  bridge: TvOsHostBridge
): MountedTvApp {
  const container: TvContainer = {
    rootId: 0,
    bridge,
    pendingOps: [],
    children: [],
    nextId: 1,
    detachFlushScheduled: false
  };

  const root = tvReconciler.createContainer(
    container,
    LegacyRoot,
    null,
    false,
    null,
    '',
    (error: Error) => {
      if (typeof console !== 'undefined' && typeof console.error === 'function') {
        console.error(error);
      }
    },
    null
  );

  tvReconciler.flushSync(() => {
    tvReconciler.updateContainer(element, root, null, null);
  });

  return {
    update(nextElement: ReactElement): void {
      tvReconciler.flushSync(() => {
        tvReconciler.updateContainer(nextElement, root, null, null);
      });
    },
    unmount(): void {
      tvReconciler.flushSync(() => {
        tvReconciler.updateContainer(null, root, null, null);
      });
      tvReconciler.flushPassiveEffects();
      flushPendingOps(container);
    }
  };
}
