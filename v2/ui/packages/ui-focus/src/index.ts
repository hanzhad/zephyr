export type FocusPane = "rail" | "detail";

export type PlaybackPhase = "Idle" | "Resolving" | "Buffering" | "Playing" | "Paused";

export type FocusKey = "Up" | "Down" | "Left" | "Right" | "Select" | "Back";

export interface Route {
  readonly screen: string;
  readonly railId?: string;
  readonly cardIndex?: number;
  readonly itemKey?: string;
}

export interface SettingsSection {
  readonly id: string;
  readonly items: readonly string[];
}

export interface FocusState {
  readonly routeStack: readonly Route[];
  readonly activePane: FocusPane;
  readonly railIndex: number;
  readonly detailIndex: number;
  readonly focusMemory: Record<string, number>;
  readonly playbackPhase: PlaybackPhase;
  readonly playbackGen: number;
  readonly sections: readonly SettingsSection[];
}

export interface StopCommand {
  readonly Stop: {
    readonly expected_gen: number;
  };
}

export type FocusCommand = StopCommand | null;

export interface FocusResult {
  readonly state: FocusState;
  readonly command: FocusCommand;
}

function clamp(value: number, min: number, max: number): number {
  if (value < min) return min;
  if (value > max) return max;
  return value;
}

function cloneRoutes(routes: readonly Route[]): readonly Route[] {
  return routes.map((route) => ({ ...route }));
}

function cloneSections(sections: readonly SettingsSection[]): readonly SettingsSection[] {
  return sections.map((section) => ({
    id: section.id,
    items: [...section.items],
  }));
}

function cloneFocusMemory(memory: Record<string, number>): Record<string, number> {
  return { ...memory };
}

function updateFocusMemory(
  memory: Record<string, number>,
  sectionId: string | undefined,
  index: number,
): Record<string, number> {
  const next = cloneFocusMemory(memory);
  if (sectionId !== undefined) {
    next[sectionId] = index;
  }
  return next;
}

export function createFocusState(overrides: Partial<FocusState> = {}): FocusState {
  const routeStack =
    overrides.routeStack && overrides.routeStack.length > 0
      ? cloneRoutes(overrides.routeStack)
      : [{ screen: "Home" }];
  const sections = overrides.sections ? cloneSections(overrides.sections) : [];
  const maxRail = Math.max(0, sections.length - 1);
  const railIndex = clamp(overrides.railIndex ?? 0, 0, maxRail);
  const activeSection = sections[railIndex];
  const maxDetail = Math.max(0, (activeSection?.items.length ?? 0) - 1);
  const detailIndex = clamp(overrides.detailIndex ?? 0, 0, maxDetail);
  const focusMemory = cloneFocusMemory(overrides.focusMemory ?? {});

  return {
    routeStack,
    activePane: overrides.activePane ?? "rail",
    railIndex,
    detailIndex,
    focusMemory,
    playbackPhase: overrides.playbackPhase ?? "Idle",
    playbackGen: overrides.playbackGen ?? 0,
    sections,
  };
}

export function handleKey(state: FocusState, key: FocusKey): FocusResult {
  const maxRail = Math.max(0, state.sections.length - 1);
  const activeSection = state.sections[state.railIndex];
  const maxDetail = Math.max(0, (activeSection?.items.length ?? 0) - 1);

  switch (key) {
    case "Back": {
      if (state.playbackPhase !== "Idle") {
        return {
          state: {
            ...state,
            routeStack: cloneRoutes(state.routeStack),
            focusMemory: cloneFocusMemory(state.focusMemory),
          },
          command: { Stop: { expected_gen: state.playbackGen } },
        };
      }

      if (state.activePane === "detail") {
        return {
          state: {
            ...state,
            activePane: "rail",
            routeStack: cloneRoutes(state.routeStack),
            focusMemory: updateFocusMemory(
              state.focusMemory,
              activeSection?.id,
              state.detailIndex,
            ),
          },
          command: null,
        };
      }

      if (state.routeStack.length > 1) {
        return {
          state: {
            ...state,
            routeStack: cloneRoutes(state.routeStack.slice(0, -1)),
            focusMemory: cloneFocusMemory(state.focusMemory),
          },
          command: null,
        };
      }

      return {
        state: {
          ...state,
          routeStack: cloneRoutes(state.routeStack),
          focusMemory: cloneFocusMemory(state.focusMemory),
        },
        command: null,
      };
    }

    case "Down": {
      if (state.activePane === "rail") {
        return {
          state: {
            ...state,
            activePane: "rail",
            railIndex: clamp(state.railIndex + 1, 0, maxRail),
            focusMemory: cloneFocusMemory(state.focusMemory),
          },
          command: null,
        };
      }
      const nextDetail = clamp(state.detailIndex + 1, 0, maxDetail);
      return {
        state: {
          ...state,
          activePane: "detail",
          detailIndex: nextDetail,
          focusMemory: updateFocusMemory(state.focusMemory, activeSection?.id, nextDetail),
        },
        command: null,
      };
    }

    case "Up": {
      if (state.activePane === "rail") {
        return {
          state: {
            ...state,
            activePane: "rail",
            railIndex: clamp(state.railIndex - 1, 0, maxRail),
            focusMemory: cloneFocusMemory(state.focusMemory),
          },
          command: null,
        };
      }
      const nextDetail = clamp(state.detailIndex - 1, 0, maxDetail);
      return {
        state: {
          ...state,
          activePane: "detail",
          detailIndex: nextDetail,
          focusMemory: updateFocusMemory(state.focusMemory, activeSection?.id, nextDetail),
        },
        command: null,
      };
    }

    case "Right":
    case "Select": {
      if (state.activePane === "rail" && activeSection && activeSection.items.length > 0) {
        const remembered = state.focusMemory[activeSection.id] ?? 0;
        return {
          state: {
            ...state,
            activePane: "detail",
            detailIndex: clamp(remembered, 0, maxDetail),
            focusMemory: cloneFocusMemory(state.focusMemory),
          },
          command: null,
        };
      }
      return {
        state: {
          ...state,
          focusMemory: cloneFocusMemory(state.focusMemory),
        },
        command: null,
      };
    }

    case "Left": {
      if (state.activePane === "detail") {
        return {
          state: {
            ...state,
            activePane: "rail",
            focusMemory: updateFocusMemory(
              state.focusMemory,
              activeSection?.id,
              state.detailIndex,
            ),
          },
          command: null,
        };
      }
      return {
        state: {
          ...state,
          focusMemory: cloneFocusMemory(state.focusMemory),
        },
        command: null,
      };
    }

    default:
      return {
        state: {
          ...state,
          focusMemory: cloneFocusMemory(state.focusMemory),
        },
        command: null,
      };
  }
}