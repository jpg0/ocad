import type {
  ChatEvent,
  ChatInfo,
  ChatSendResponse,
  ChatThread,
  DecodedRender,
  DocumentLanguage,
  FileContent,
  HealthInfo,
  ManyfoldModel,
  ProjectSummary,
  RenderMeta,
  SaveFileResult,
  SendToSlicerResult,
  ServerEvent,
  StudioMode,
  UploadResult,
} from "./types";

export class ApiError extends Error {
  readonly status: number;

  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

let unauthorizedHandler: (() => void) | null = null;

export function setUnauthorizedHandler(handler: () => void): void {
  unauthorizedHandler = handler;
}

function encodeFilePath(path: string): string {
  return path
    .split("/")
    .filter((s) => s.length > 0)
    .map((s) => encodeURIComponent(s))
    .join("/");
}

async function readErrorMessage(res: Response): Promise<string> {
  const text = await res.text();
  if (!text) return `${res.status} ${res.statusText}`;
  try {
    const parsed = JSON.parse(text) as Record<string, unknown>;
    if (typeof parsed.error === "string") return parsed.error;
    if (typeof parsed.message === "string") return parsed.message;
  } catch {
  }
  return text;
}

async function apiFetch(
  input: string,
  init?: RequestInit,
  options?: { skipAuthHandler?: boolean }
): Promise<Response> {
  const res = await fetch(input, {
    credentials: "same-origin",
    ...init,
  });
  if (res.status === 401 && !options?.skipAuthHandler && unauthorizedHandler) {
    unauthorizedHandler();
  }
  if (!res.ok) {
    throw new ApiError(res.status, await readErrorMessage(res));
  }
  return res;
}

async function apiJson<T>(
  input: string,
  init?: RequestInit,
  options?: { skipAuthHandler?: boolean }
): Promise<T> {
  const res = await apiFetch(input, init, options);
  return (await res.json()) as T;
}

function jsonPost(body?: unknown): RequestInit {
  return {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  };
}

export function decodeMeshFrame(buffer: ArrayBuffer): DecodedRender {
  const view = new DataView(buffer);
  const magic =
    String.fromCharCode(view.getUint8(0)) +
    String.fromCharCode(view.getUint8(1)) +
    String.fromCharCode(view.getUint8(2)) +
    String.fromCharCode(view.getUint8(3));
  if (magic !== "OCAD") {
    throw new Error(`Invalid binary mesh frame magic: ${magic}`);
  }

  const metaLen = view.getUint32(4, true);
  const vertexCount = view.getUint32(8, true);
  const triangleCount = view.getUint32(12, true);

  const metaBytes = new Uint8Array(buffer, 16, metaLen);
  const metaJson = new TextDecoder("utf-8").decode(metaBytes);
  const meta = JSON.parse(metaJson) as RenderMeta;

  const unalignedEnd = 16 + metaLen;
  const pad = (4 - (unalignedEnd % 4)) % 4;
  const positionsOffset = unalignedEnd + pad;
  const indicesOffset = positionsOffset + vertexCount * 3 * 4;

  const positions = new Float32Array(buffer, positionsOffset, vertexCount * 3);
  const indices = new Uint32Array(buffer, indicesOffset, triangleCount * 3);

  return { meta, positions, indices };
}

export function normalizeChatEvent(payload: unknown): ChatEvent | null {
  let raw: unknown = payload;
  if (typeof raw === "string") {
    const trimmed = raw.trim();
    if (!trimmed) return null;
    try {
      raw = JSON.parse(trimmed);
    } catch {
      return null;
    }
  }
  if (!raw || typeof raw !== "object") return null;

  let obj = raw as Record<string, unknown>;
  if (typeof obj.line === "string") {
    const trimmed = obj.line.trim();
    if (!trimmed) return null;
    try {
      raw = JSON.parse(trimmed);
      if (!raw || typeof raw !== "object") return null;
      obj = raw as Record<string, unknown>;
    } catch {
      return null;
    }
  }

  switch (obj.type) {
    case "session":
      return typeof obj.session_id === "string"
        ? { type: "session", session_id: obj.session_id }
        : null;
    case "text":
      return typeof obj.text === "string"
        ? { type: "text", text: obj.text }
        : null;
    case "tool":
      return typeof obj.name === "string"
        ? { type: "tool", name: obj.name }
        : null;
    case "error":
      return {
        type: "error",
        message:
          typeof obj.message === "string"
            ? obj.message
            : typeof obj.error === "string"
            ? obj.error
            : JSON.stringify(obj),
      };
    case "finished":
      return { type: "finished" };
    default:
      return null;
  }
}

export async function getHealth(): Promise<HealthInfo> {
  return apiJson<HealthInfo>("/api/health", undefined, {
    skipAuthHandler: true,
  });
}

export async function login(token: string): Promise<{ ok: boolean }> {
  return apiJson<{ ok: boolean }>("/api/auth/login", jsonPost({ token }), {
    skipAuthHandler: true,
  });
}

export async function logout(): Promise<void> {
  await apiFetch("/api/auth/logout", { method: "POST" });
}

export async function listProjects(): Promise<ProjectSummary[]> {
  const res = await apiJson<{ projects: ProjectSummary[] }>("/api/projects");
  return res.projects;
}

export async function createProject(params: {
  name: string;
  initial_file?: string;
  language?: DocumentLanguage;
}): Promise<ProjectSummary> {
  return apiJson<ProjectSummary>("/api/projects", jsonPost(params));
}

export async function deleteProject(project: string): Promise<void> {
  await apiFetch(`/api/projects/${encodeURIComponent(project)}`, {
    method: "DELETE",
  });
}

export async function readProjectFile(
  project: string,
  path: string
): Promise<FileContent> {
  return apiJson<FileContent>(
    `/api/projects/${encodeURIComponent(project)}/files/${encodeFilePath(path)}`
  );
}

export async function writeProjectFile(
  project: string,
  path: string,
  contents: string,
  syncNow: boolean
): Promise<SaveFileResult> {
  return apiJson<SaveFileResult>(
    `/api/projects/${encodeURIComponent(project)}/files/${encodeFilePath(path)}`,
    {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ contents, sync_now: syncNow }),
    }
  );
}

export async function uploadProjectFile(
  project: string,
  filename: string,
  body: ArrayBuffer
): Promise<UploadResult> {
  const url = `/api/projects/${encodeURIComponent(project)}/upload?filename=${encodeURIComponent(filename)}`;
  return apiJson<UploadResult>(url, {
    method: "POST",
    headers: { "Content-Type": "application/octet-stream" },
    body,
  });
}

export async function deleteProjectFile(
  project: string,
  path: string
): Promise<void> {
  await apiFetch(
    `/api/projects/${encodeURIComponent(project)}/files/${encodeFilePath(path)}`,
    { method: "DELETE" }
  );
}

export async function renameProjectFile(
  project: string,
  from: string,
  to: string
): Promise<void> {
  await apiFetch(
    `/api/projects/${encodeURIComponent(project)}/rename-file`,
    jsonPost({ from, to })
  );
}

export async function renderModel(params: {
  project: string;
  file: string;
  source: string;
  language: DocumentLanguage;
  tessellationDeg: number;
  deadlineMs?: number;
}): Promise<DecodedRender> {
  const res = await apiFetch(
    "/api/render",
    jsonPost({
      project: params.project,
      file: params.file,
      source: params.source,
      language: params.language,
      tessellation_deg: params.tessellationDeg,
      deadline_ms: params.deadlineMs ?? 5000,
    })
  );
  const buffer = await res.arrayBuffer();
  return decodeMeshFrame(buffer);
}

export async function convertScadToOcad(params: {
  project: string;
  file?: string;
  source: string;
}): Promise<string> {
  const res = await apiJson<{ source: string }>(
    "/api/convert",
    jsonPost(params)
  );
  return res.source;
}

function triggerBlobDownload(blob: Blob, filename: string): void {
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  document.body.appendChild(link);
  link.click();
  link.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export async function exportStl(params: {
  project: string;
  file: string;
  source: string;
  language: DocumentLanguage;
}): Promise<string> {
  const res = await apiFetch("/api/export/stl", jsonPost(params));
  const blob = await res.blob();
  const base = params.file.split("/").pop() ?? "model";
  const filename = base.replace(/\.(ocad|ml|scad)$/i, "") + ".stl";
  triggerBlobDownload(blob, filename);
  return filename;
}

export async function exportStep(params: {
  project: string;
  file: string;
  source: string;
  language: DocumentLanguage;
}): Promise<string> {
  const res = await apiFetch("/api/export/step", jsonPost(params));
  const blob = await res.blob();
  const base = params.file.split("/").pop() ?? "model";
  const filename = base.replace(/\.(ocad|ml|scad)$/i, "") + ".step";
  triggerBlobDownload(blob, filename);
  return filename;
}

export async function sendToSlicer(params: {
  project: string;
  file: string;
  source: string;
  language: DocumentLanguage;
  format?: "stl" | "step";
  printer?: string;
  process?: string;
  settings?: Record<string, unknown>;
}): Promise<SendToSlicerResult> {
  return apiJson<SendToSlicerResult>(
    `/api/projects/${encodeURIComponent(params.project)}/send-to-slicer`,
    jsonPost({
      file: params.file,
      source: params.source,
      language: params.language,
      format: params.format ?? "stl",
      printer: params.printer,
      process: params.process,
      settings: params.settings,
    })
  );
}

export async function listManyfoldModels(q?: string): Promise<ManyfoldModel[]> {
  const suffix = q ? `?q=${encodeURIComponent(q)}` : "";
  const res = await apiJson<{ models: ManyfoldModel[] }>(
    `/api/manyfold/models${suffix}`
  );
  return res.models;
}

export async function openManyfoldModel(
  manyfoldId: string
): Promise<ProjectSummary> {
  return apiJson<ProjectSummary>(
    "/api/manyfold/open",
    jsonPost({ manyfold_id: manyfoldId })
  );
}

export async function syncPull(project: string): Promise<ProjectSummary> {
  return apiJson<ProjectSummary>(
    `/api/projects/${encodeURIComponent(project)}/sync/pull`,
    { method: "POST" }
  );
}

export async function syncPush(project: string): Promise<ProjectSummary> {
  return apiJson<ProjectSummary>(
    `/api/projects/${encodeURIComponent(project)}/sync/push`,
    { method: "POST" }
  );
}

export async function getChatInfo(): Promise<ChatInfo> {
  return apiJson<ChatInfo>("/api/chat/info");
}

export async function getProjectChat(project: string): Promise<ChatThread> {
  return apiJson<ChatThread>(
    `/api/projects/${encodeURIComponent(project)}/chat`
  );
}

export async function sendProjectChat(
  project: string,
  params: {
    prompt: string;
    active_file?: string;
    active_mode?: StudioMode;
    model?: string;
    session_id?: string | null;
  }
): Promise<ChatSendResponse> {
  return apiJson<ChatSendResponse>(
    `/api/projects/${encodeURIComponent(project)}/chat/send`,
    jsonPost({
      prompt: params.prompt,
      active_file: params.active_file,
      active_mode: params.active_mode,
      model: params.model,
      session_id: params.session_id ?? undefined,
    })
  );
}

export async function stopProjectChat(project: string): Promise<void> {
  await apiFetch(`/api/projects/${encodeURIComponent(project)}/chat/stop`, {
    method: "POST",
  });
}

export async function resetProjectChat(project: string): Promise<void> {
  await apiFetch(`/api/projects/${encodeURIComponent(project)}/chat/reset`, {
    method: "POST",
  });
}

export function subscribeEvents(
  onEvent: (event: ServerEvent) => void,
  onStatusChange?: (connected: boolean) => void
): () => void {
  const source = new EventSource("/api/events", { withCredentials: true });
  source.onopen = () => onStatusChange?.(true);
  source.onerror = () => onStatusChange?.(false);
  source.onmessage = (msg) => {
    try {
      const parsed = JSON.parse(msg.data) as ServerEvent;
      if (parsed && typeof parsed === "object" && "kind" in parsed) {
        onEvent(parsed);
      }
    } catch {
    }
  };
  return () => {
    source.close();
  };
}
