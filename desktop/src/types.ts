export type DocumentLanguage = "ocad" | "openscad";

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

export interface ExportResult {
  backend: string;
  triangles: number;
  fidelity: string;
  degradations: Degradation[];
}

export interface ChatModelInfo {
  id: string;
  display_name: string;
}

export interface ChatHarnessInfo {
  id: string;
  display_name: string;
  available: boolean;
  models: ChatModelInfo[];
}

export type ChatEvent =
  | { type: "session"; session_id: string }
  | { type: "text"; text: string }
  | { type: "tool"; name: string }
  | { type: "error"; message: string }
  | { type: "finished" };

export interface ChatMessage {
  role: "user" | "assistant" | "tool" | "error" | "note";
  text: string;
}

export interface ChatThread {
  session_id: string;
  messages: ChatMessage[];
}

export interface DocumentTab {
  id: string;
  title: string;
  language: DocumentLanguage;
  filePath: string | null;
  source: string;
  savedSource: string;
  dirty: boolean;
  lastMtimeMs: number | null;
  lastRender: DecodedRender | null;
  lastError: string | null;
}
