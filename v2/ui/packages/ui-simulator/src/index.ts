import type {
  ClientCommand,
  CoreEvent,
  MediaItem,
} from "../../contracts-ts/src/index.ts";
import {
  createFocusState,
  handleKey,
  type FocusCommand,
  type FocusKey,
  type FocusState,
  type PlaybackPhase as FocusPlaybackPhase,
} from "../../ui-focus/src/index.ts";
import {
  createKernelClient,
  type KernelClient,
  type KernelTransport,
} from "../../ui-kernel-client/src/index.ts";
import type { Unsubscribe } from "../../ui-ports/src/index.ts";
import {
  createHostRoot,
  type HostRootConfig,
  type UiFrame,
} from "../../ui-react-host/src/index.ts";
import {
  createCatalogScreen,
  createEmptyScreen,
  createErrorScreen,
  createHomeScreen,
  createPlayerScreen,
  createSearchScreen,
  createSettingsScreen,
  renderScreenToHostElement,
  type SettingsSectionSpec,
  type TvScreenSpec,
} from "../../ui-screen-tv/src/index.ts";
import {
  selectAudioViewModel,
  selectPlayerViewModel,
  type CatalogFilter,
} from "../../ui-viewmodels/src/index.ts";

export type SimulatorScreenName =
  | "Home"
  | "Catalog"
  | "Search"
  | "Settings"
  | "Player"
  | "Error"
  | "Empty";

export interface MountScreenParams {
  readonly title?: string;
  readonly message?: string;
  readonly retryLabel?: string;
  readonly filter?: CatalogFilter;
  readonly query?: string;
}

export interface FakeKernelTransport extends KernelTransport {
  readonly sent: ClientCommand[];
  emit(event: CoreEvent): void;
}

export interface UiSimulatorOptions {
  readonly viewport: HostRootConfig;
  readonly items?: readonly MediaItem[];
  readonly sections?: readonly SettingsSectionSpec[];
  readonly transport?: KernelTransport;
  readonly onError?: (error: unknown) => void;
}

export interface SimulatorFrameResult {
  readonly screen: TvScreenSpec;
  readonly frame: UiFrame;
  readonly focus: FocusState;
  readonly command: FocusCommand;
}

export interface UiSimulator {
  readonly transport: KernelTransport;
  readonly client: KernelClient;
  mountScreen(
    screen: SimulatorScreenName,
    params?: MountScreenParams,
  ): SimulatorFrameResult;
  dispatchKey(key: FocusKey): SimulatorFrameResult;
  getFocusState(): FocusState;
  getLastError(): unknown;
  dispose(): void;
}

function toFocusPlaybackPhase(phase: string): FocusPlaybackPhase {
  if (
    phase === "Resolving" ||
    phase === "Playing" ||
    phase === "Paused" ||
    phase === "Idle"
  ) {
    return phase;
  }
  return "Idle";
}

export function createFakeKernelTransport(): FakeKernelTransport {
  const sent: ClientCommand[] = [];
  const listeners = new Map<number, (event: CoreEvent) => void>();
  let nextListenerId = 1;

  return {
    sent,

    send(command: ClientCommand): Promise<void> {
      sent.push(command);
      return Promise.resolve();
    },

    subscribe(listener: (event: CoreEvent) => void): Unsubscribe {
      const id = nextListenerId++;
      listeners.set(id, listener);
      let active = true;
      return () => {
        if (!active) {
          return;
        }
        active = false;
        listeners.delete(id);
      };
    },

    emit(event: CoreEvent): void {
      for (const listener of [...listeners.values()]) {
        listener(event);
      }
    },
  };
}

export function createUiSimulator(options: UiSimulatorOptions): UiSimulator {
  const viewport: HostRootConfig = {
    width: options.viewport.width,
    height: options.viewport.height,
    surface_epoch: options.viewport.surface_epoch,
  };
  const items: readonly MediaItem[] = options.items ? [...options.items] : [];
  const sections: readonly SettingsSectionSpec[] = options.sections
    ? options.sections.map((section) => ({
        id: section.id,
        label: section.label,
        items: [...section.items],
      }))
    : [];
  const transport = options.transport ?? createFakeKernelTransport();
  const client = createKernelClient(transport);
  const host = createHostRoot(viewport);

  const eventLog: CoreEvent[] = [];
  let disposed = false;
  let hasMounted = false;
  let currentScreen: SimulatorScreenName = "Home";
  let currentParams: MountScreenParams = {};
  let lastError: unknown = null;

  let focus: FocusState = createFocusState({
    routeStack: [{ screen: currentScreen }],
    activePane: "rail",
    railIndex: 0,
    detailIndex: 0,
    playbackPhase: toFocusPlaybackPhase(client.getPlaybackSnapshot().phase),
    playbackGen: client.getPlaybackSnapshot().gen,
    sections: sections.map((section) => ({
      id: section.id,
      items: section.items,
    })),
  });

  const unsubscribe = client.subscribe((event: CoreEvent) => {
    if (disposed) {
      return;
    }
    eventLog.push(event);
    if (typeof event === "object" && event !== null && "PlaybackState" in event) {
      const snap = event.PlaybackState.snapshot;
      focus = {
        ...focus,
        playbackPhase: toFocusPlaybackPhase(snap.phase),
        playbackGen: snap.gen,
      };
    }
  });

  function buildScreen(
    screenName: SimulatorScreenName,
    params: MountScreenParams,
  ): TvScreenSpec {
    switch (screenName) {
      case "Home":
        return createHomeScreen({
          items,
          focus,
          ...(params.title !== undefined ? { title: params.title } : {}),
        });
      case "Catalog":
        return createCatalogScreen({
          items,
          focus,
          ...(params.filter !== undefined ? { filter: params.filter } : {}),
          ...(params.title !== undefined ? { title: params.title } : {}),
        });
      case "Search":
        return createSearchScreen({
          items,
          query: params.query ?? "",
          focus,
          ...(params.title !== undefined ? { title: params.title } : {}),
        });
      case "Settings":
        return createSettingsScreen({
          sections,
          focus,
        });
      case "Player": {
        const playback = client.getPlaybackSnapshot();
        const matched =
          playback.media_id !== null
            ? items.find((item) => item.id === playback.media_id) ?? null
            : null;
        return createPlayerScreen({
          player: selectPlayerViewModel(playback, matched),
          audio: selectAudioViewModel(client.getAudioSnapshot(), eventLog),
          focus,
        });
      }
      case "Error":
        return createErrorScreen({
          title: params.title ?? "Error",
          message: params.message ?? "",
          ...(params.retryLabel !== undefined
            ? { retryLabel: params.retryLabel }
            : {}),
        });
      case "Empty":
        return createEmptyScreen({
          title: params.title ?? "Empty",
          message: params.message ?? "",
        });
    }
  }

  function renderFrame(screen: TvScreenSpec, forceMount: boolean): UiFrame {
    const element = renderScreenToHostElement(screen, viewport);
    if (forceMount || !hasMounted) {
      hasMounted = true;
      return host.mount(element);
    }
    return host.update(element);
  }

  function ensureActive(): void {
    if (disposed) {
      throw new Error("UiSimulator has been disposed");
    }
  }

  return {
    transport,
    client,

    mountScreen(
      screenName: SimulatorScreenName,
      params: MountScreenParams = {},
    ): SimulatorFrameResult {
      ensureActive();
      currentScreen = screenName;
      currentParams = { ...params };
      const playback = client.getPlaybackSnapshot();
      focus = createFocusState({
        routeStack: [{ screen: screenName }],
        activePane: "rail",
        railIndex: 0,
        detailIndex: 0,
        playbackPhase: toFocusPlaybackPhase(playback.phase),
        playbackGen: playback.gen,
        sections: sections.map((section) => ({
          id: section.id,
          items: section.items,
        })),
      });
      const screen = buildScreen(currentScreen, currentParams);
      const frame = renderFrame(screen, true);
      return { screen, frame, focus, command: null };
    },

    dispatchKey(key: FocusKey): SimulatorFrameResult {
      ensureActive();
      const result = handleKey(focus, key);
      focus = result.state;
      if (result.command !== null) {
        void client.send(result.command).catch((error: unknown) => {
          lastError = error;
          if (!disposed && options.onError !== undefined) {
            options.onError(error);
          }
        });
      }
      const screen = buildScreen(currentScreen, currentParams);
      const frame = renderFrame(screen, false);
      return { screen, frame, focus, command: result.command };
    },

    getFocusState(): FocusState {
      return focus;
    },

    getLastError(): unknown {
      return lastError;
    },

    dispose(): void {
      if (disposed) {
        return;
      }
      disposed = true;
      unsubscribe();
      client.dispose();
      host.unmount();
    },
  };
}
