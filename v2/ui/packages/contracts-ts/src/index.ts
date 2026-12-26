/**
 * Canonical TypeScript contract definitions mirroring v2/crates/contracts.
 * All tagged enums use serde default externally tagged JSON representation.
 */

export type AssetId = string;
export type AssetVariant = "Thumb" | "Poster" | "Backdrop" | "Logo";
export type DeviceId = string;
export type PlaybackGen = number;

export interface RectU32 {
  x: number;
  y: number;
  width: number;
  height: number;
}

export type KeyCode =
  | "Up"
  | "Down"
  | "Left"
  | "Right"
  | "Select"
  | "Back"
  | "Home"
  | "PlayPause"
  | "VolumeUp"
  | "VolumeDown"
  | "Mute";

export interface ColorRgba {
  r: number;
  g: number;
  b: number;
  a: number;
}

export interface UvRect {
  u0: number;
  v0: number;
  u1: number;
  v1: number;
}

export type TextureKey =
  | { Asset: { id: AssetId, variant: AssetVariant } }
  | { GlyphAtlas: number };

export type TextureFormat = "Rgba8" | "Alpha8";

export interface ViewportSpec {
  width: number;
  height: number;
  surface_epoch: number;
}

export type DrawOp =
  | { Rect: { dst: RectU32, color: ColorRgba, radius: number } }
  | { LinearGradient: { dst: RectU32, start: ColorRgba, end: ColorRgba, angle_deg: number } }
  | { ShadowQuad: { dst: RectU32, color: ColorRgba, spread: number, radius: number } }
  | { TexturedQuad: { key: TextureKey, src_uv: UvRect, dst: RectU32, tint: ColorRgba } }
  | { PushClip: { rect: RectU32 } }
  | "PopClip";

export interface UiFrame {
  frame_id: number;
  surface_epoch: number;
  viewport: RectU32;
  dirty_rects: RectU32[];
  ops: DrawOp[];
}

export type AudioOutputKind = "Preferred" | "Bluetooth" | "Hdmi" | "Jack" | "Null";

export interface AudioRoute {
  kind: AudioOutputKind;
  device_id: DeviceId;
  label: string;
}

export type OsEvent =
  | { AudioRouteLost: { device_id: DeviceId, reason: string } }
  | { AudioRouteChanged: { route: AudioRoute, is_fallback: boolean } }
  | { HardwareKey: KeyCode };

export type ProviderId = string;
export type MediaKind = "LiveChannel" | "Movie" | "Series" | "Episode";
export type DrmScheme = "None" | "Widevine" | "PlayReady" | "FairPlay";

export interface MediaItem {
  id: string;
  provider: ProviderId;
  kind: MediaKind;
  title: string;
  category: string | null;
  poster_asset: AssetId | null;
  duration_sec: number | null;
  drm_scheme: DrmScheme;
}

export type ProviderError =
  | { DrmUnsupported: { scheme: DrmScheme } }
  | { AuthRequired: { provider: ProviderId } }
  | { VaultLocked: { provider: ProviderId } }
  | { RateLimited: { retry_after_sec: number | null } }
  | { Network: { message: string } }
  | { NotFound: { resource: string } };

/** Redacted wire representation of v2/crates/contracts::data::SecretValue. */
export type SecretValue = "[REDACTED]";

export const KERNEL_PROTOCOL_VERSION = 1 as const;

export interface KernelProtocol {
  version: number;
}

export type AudioControlCmd =
  | { SetVolume: { level_pct: number } }
  | { SetMute: { muted: boolean } }
  | { SelectDevice: { device_id: DeviceId } };

export type ClientCommand =
  | { Play: { media_id: string, gen: PlaybackGen } }
  | { Stop: { expected_gen: PlaybackGen } }
  | { Pause: { expected_gen: PlaybackGen } }
  | { Resume: { expected_gen: PlaybackGen } }
  | { Seek: { expected_gen: PlaybackGen, position_sec: number } }
  | { AudioControl: AudioControlCmd }
  | { Resync: { since_rev: number } }
  | { HardwareKey: KeyCode };

export type ToastKind = "Info" | "Warning" | "Error" | "AudioFallback";
export type PlaybackPhase = "Idle" | "Resolving" | "Playing" | "Paused" | "Error";

export interface PlaybackSnapshot {
  phase: PlaybackPhase;
  gen: PlaybackGen;
  media_id: string | null;
  position_sec: number;
}

export interface AudioSnapshot {
  volume_pct: number;
  muted: boolean;
  active_route: AudioRoute;
  is_fallback: boolean;
}

export type CoreEvent =
  | { Toast: { kind: ToastKind, message: string } }
  | { PlaybackState: { state_rev: number, snapshot: PlaybackSnapshot } }
  | { AudioState: { state_rev: number, snapshot: AudioSnapshot } }
  | { HardwareKey: KeyCode };
