export type FocusPane = "rail" | "detail";

export type PlaybackPhase = "Idle" | "Resolving" | "Playing" | "Paused";

export type FocusKey = "Up" | "Down" | "Left" | "Right" | "Select" | "Back";

export interface Route {
  readonly screen: string;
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

  return {
    routeStack,
    activePane: overrides.activePane ?? "rail",
    railIndex,
    detailIndex,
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
          },
          command: { Stop: { expected_gen: state.playbackGen } },
        };
      }

      if (state.routeStack.length > 1) {
        return {
          state: {
            ...state,
            routeStack: cloneRoutes(state.routeStack.slice(0, -1)),
          },
          command: null,
        };
      }

      return {
        state: {
          ...state,
          routeStack: cloneRoutes(state.routeStack),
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
          },
          command: null,
        };
      }
      return {
        state: {
          ...state,
          activePane: "detail",
          detailIndex: clamp(state.detailIndex + 1, 0, maxDetail),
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
          },
          command: null,
        };
      }
      return {
        state: {
          ...state,
          activePane: "detail",
          detailIndex: clamp(state.detailIndex - 1, 0, maxDetail),
        },
        command: null,
      };
    }

    case "Right":
    case "Select": {
      if (state.activePane === "rail" && activeSection && activeSection.items.length > 0) {
        return {
          state: {
            ...state,
            activePane: "detail",
            detailIndex: 0,
          },
          command: null,
        };
      }
      return {
        state: { ...state },
        command: null,
      };
    }

    case "Left": {
      if (state.activePane === "detail") {
        return {
          state: {
            ...state,
            activePane: "rail",
          },
          command: null,
        };
      }
      return {
        state: { ...state },
        command: null,
      };
    }

    default:
      return {
        state: { ...state },
        command: null,
      };
  }
}
