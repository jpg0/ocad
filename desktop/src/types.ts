export type DocumentLanguage = "ocad" | "openscad";

export type StudioMode = "design" | "slice" | "print";

export type SyncStatus =
  | "idle"
  | "syncing"
  | "synced"
  | "error"
  | "unconfigured";

export type ViewPreset =
  | "iso"
  | "front"
  | "back"
  | "left"
  | "right"
  | "top"
  | "bottom";

export interface SourcePosition {
  line: number;
  col: number;
}

export interface ScadDiagnostic {
  kind: string;
  phase: string | null;
  message: string;
  position: SourcePosition | null;
}

export interface Degradation {
  op: string;
  node: string | null;
  kind: string;
  wrong_geometry: boolean;
  message: string;
}

export interface RenderMeta {
  backend: string;
  fidelity: string;
  why_not_brep: string | null;
  degradations: Degradation[];
  diagnostics: ScadDiagnostic[];
  vertices: number;
  triangles: number;
  elapsed_ms: number;
}

export interface DecodedRender {
  meta: RenderMeta;
  positions: Float32Array;
  indices: Uint32Array;
}

export interface HealthInfo {
  ok: boolean;
  manyfold_configured: boolean;
  pancake_configured: boolean;
  bambuddy_configured: boolean;
  bambuddy_url: string | null;
  auth_required: boolean;
}

export interface ProjectSummary {
  id: string;
  name: string;
  files: string[];
  manyfold_id: string | null;
  pancake_project_id: string | null;
  sync_status: SyncStatus;
  sync_error: string | null;
  updated_at_ms: number;
}

export interface FileContent {
  path: string;
  contents: string;
  mtime_ms: number;
}

export interface SaveFileResult {
  mtime_ms: number;
  sync_status: SyncStatus;
}

export interface UploadResult {
  path: string;
  bytes: number;
}

export interface ManyfoldModel {
  id: string;
  name: string;
  slug: string;
  updated_at: string;
  files: string[];
}

export interface SendToSlicerResult {
  pancake_project_id: string;
  slicer_url: string;
  sha256: string;
  triangles: number;
  warning?: string;
}

export interface ChatModelInfo {
  id: string;
  display_name: string;
}

export interface ChatInfo {
  available: boolean;
  models: ChatModelInfo[];
}

export type ChatEvent =
  | { type: "session"; session_id: string }
  | { type: "text"; text: string }
  | { type: "tool"; name: string; input?: Record<string, unknown> }
  | { type: "error"; message: string }
  | { type: "finished" };

export interface ChatMessage {
  role: "user" | "assistant" | "tool" | "error" | "note";
  text: string;
  toolName?: string;
  toolInput?: Record<string, unknown>;
}

export interface ChatThread {
  session_id: string | null;
  messages: ChatMessage[];
  streaming: boolean;
}

export interface ChatSendResponse {
  request_id: string;
}

export type ServerEvent =
  | {
      kind: "chat";
      project: string;
      request_id: string;
      event: ChatEvent;
    }
  | {
      kind: "file_changed";
      project: string;
      path: string;
      mtime_ms: number;
    }
  | {
      kind: "sync";
      project: string;
      status: SyncStatus;
      message?: string;
    }
  | {
      kind: "slicer_updated";
      project: string;
      pancake_project_id: string;
      slicer_url: string;
    };
