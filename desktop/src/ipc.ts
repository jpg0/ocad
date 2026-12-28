import { decodeMeshFrame } from "./meshFrame";
import type {
  ChatInfo,
  ChatSendResponse,
  ChatThread,
  DecodedRender,
  DocumentLanguage,
  FileContent,
  HealthInfo,
  ManyfoldModel,
  ProjectSummary,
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

export interface ExportResult {
  blob: Blob;
  filename: string;
}

export interface ApiClient {
  setUnauthorizedHandler(handler: () => void): void;
  getHealth(): Promise<HealthInfo>;
  login(token: string): Promise<{ ok: boolean }>;
  listProjects(): Promise<ProjectSummary[]>;
  createProject(params: {
    name: string;
    initial_file?: string;
    language?: DocumentLanguage;
  }): Promise<ProjectSummary>;
  deleteProject(project: string): Promise<void>;
  readProjectFile(project: string, path: string): Promise<FileContent>;
  writeProjectFile(
    project: string,
    path: string,
    contents: string,
    syncNow: boolean
  ): Promise<SaveFileResult>;
  uploadProjectFile(
    project: string,
    filename: string,
    body: ArrayBuffer
  ): Promise<UploadResult>;
  deleteProjectFile(project: string, path: string): Promise<void>;
  renameProjectFile(project: string, from: string, to: string): Promise<void>;
  renderModel(params: {
    project: string;
    file: string;
    source: string;
    language: DocumentLanguage;
    tessellationDeg: number;
    deadlineMs?: number;
  }): Promise<DecodedRender>;
  convertScadToOcad(params: {
    project: string;
    file?: string;
    source: string;
  }): Promise<string>;
  exportStl(params: {
    project: string;
    file: string;
    source: string;
    language: DocumentLanguage;
  }): Promise<ExportResult>;
  exportStep(params: {
    project: string;
    file: string;
    source: string;
    language: DocumentLanguage;
  }): Promise<ExportResult>;
  sendToSlicer(params: {
    project: string;
    file: string;
    source: string;
    language: DocumentLanguage;
    format?: "stl" | "step";
    printer?: string;
    process?: string;
    settings?: Record<string, unknown>;
  }): Promise<SendToSlicerResult>;
  listManyfoldModels(q?: string): Promise<ManyfoldModel[]>;
  openManyfoldModel(manyfoldId: string): Promise<ProjectSummary>;
  syncPull(project: string): Promise<ProjectSummary>;
  syncPush(project: string): Promise<ProjectSummary>;
  getChatInfo(): Promise<ChatInfo>;
  getProjectChat(project: string): Promise<ChatThread>;
  sendProjectChat(
    project: string,
    params: {
      prompt: string;
      active_file?: string;
      active_mode?: StudioMode;
      model?: string;
      session_id?: string | null;
    }
  ): Promise<ChatSendResponse>;
  stopProjectChat(project: string): Promise<void>;
  resetProjectChat(project: string): Promise<void>;
  subscribeEvents(
    onEvent: (event: ServerEvent) => void,
    onStatusChange?: (connected: boolean) => void
  ): () => void;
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

function jsonPost(body?: unknown): RequestInit {
  return {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  };
}

function exportFilename(file: string, ext: ".stl" | ".step"): string {
  const base = file.split("/").pop() ?? "model";
  return base.replace(/\.(ocad|ml|scad)$/i, "") + ext;
}

export class HttpApiClient implements ApiClient {
  private unauthorizedHandler: (() => void) | null = null;

  setUnauthorizedHandler(handler: () => void): void {
    this.unauthorizedHandler = handler;
  }

  private async apiFetch(
    input: string,
    init?: RequestInit,
    options?: { skipAuthHandler?: boolean }
  ): Promise<Response> {
    const res = await fetch(input, {
      credentials: "same-origin",
      ...init,
    });
    if (
      res.status === 401 &&
      !options?.skipAuthHandler &&
      this.unauthorizedHandler
    ) {
      this.unauthorizedHandler();
    }
    if (!res.ok) {
      throw new ApiError(res.status, await readErrorMessage(res));
    }
    return res;
  }

  private async apiJson<T>(
    input: string,
    init?: RequestInit,
    options?: { skipAuthHandler?: boolean }
  ): Promise<T> {
    const res = await this.apiFetch(input, init, options);
    return (await res.json()) as T;
  }

  async getHealth(): Promise<HealthInfo> {
    return this.apiJson<HealthInfo>("/api/health", undefined, {
      skipAuthHandler: true,
    });
  }

  async login(token: string): Promise<{ ok: boolean }> {
    return this.apiJson<{ ok: boolean }>(
      "/api/auth/login",
      jsonPost({ token }),
      { skipAuthHandler: true }
    );
  }

  async listProjects(): Promise<ProjectSummary[]> {
    const res = await this.apiJson<{ projects: ProjectSummary[] }>(
      "/api/projects"
    );
    return res.projects;
  }

  async createProject(params: {
    name: string;
    initial_file?: string;
    language?: DocumentLanguage;
  }): Promise<ProjectSummary> {
    return this.apiJson<ProjectSummary>("/api/projects", jsonPost(params));
  }

  async deleteProject(project: string): Promise<void> {
    await this.apiFetch(`/api/projects/${encodeURIComponent(project)}`, {
      method: "DELETE",
    });
  }

  async readProjectFile(project: string, path: string): Promise<FileContent> {
    return this.apiJson<FileContent>(
      `/api/projects/${encodeURIComponent(project)}/files/${encodeFilePath(path)}`
    );
  }

  async writeProjectFile(
    project: string,
    path: string,
    contents: string,
    syncNow: boolean
  ): Promise<SaveFileResult> {
    return this.apiJson<SaveFileResult>(
      `/api/projects/${encodeURIComponent(project)}/files/${encodeFilePath(path)}`,
      {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ contents, sync_now: syncNow }),
      }
    );
  }

  async uploadProjectFile(
    project: string,
    filename: string,
    body: ArrayBuffer
  ): Promise<UploadResult> {
    const url = `/api/projects/${encodeURIComponent(project)}/upload?filename=${encodeURIComponent(filename)}`;
    return this.apiJson<UploadResult>(url, {
      method: "POST",
      headers: { "Content-Type": "application/octet-stream" },
      body,
    });
  }

  async deleteProjectFile(project: string, path: string): Promise<void> {
    await this.apiFetch(
      `/api/projects/${encodeURIComponent(project)}/files/${encodeFilePath(path)}`,
      { method: "DELETE" }
    );
  }

  async renameProjectFile(
    project: string,
    from: string,
    to: string
  ): Promise<void> {
    await this.apiFetch(
      `/api/projects/${encodeURIComponent(project)}/rename-file`,
      jsonPost({ from, to })
    );
  }

  async renderModel(params: {
    project: string;
    file: string;
    source: string;
    language: DocumentLanguage;
    tessellationDeg: number;
    deadlineMs?: number;
  }): Promise<DecodedRender> {
    const res = await this.apiFetch(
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

  async convertScadToOcad(params: {
    project: string;
    file?: string;
    source: string;
  }): Promise<string> {
    const res = await this.apiJson<{ source: string }>(
      "/api/convert",
      jsonPost(params)
    );
    return res.source;
  }

  async exportStl(params: {
    project: string;
    file: string;
    source: string;
    language: DocumentLanguage;
  }): Promise<ExportResult> {
    const res = await this.apiFetch("/api/export/stl", jsonPost(params));
    const blob = await res.blob();
    return { blob, filename: exportFilename(params.file, ".stl") };
  }

  async exportStep(params: {
    project: string;
    file: string;
    source: string;
    language: DocumentLanguage;
  }): Promise<ExportResult> {
    const res = await this.apiFetch("/api/export/step", jsonPost(params));
    const blob = await res.blob();
    return { blob, filename: exportFilename(params.file, ".step") };
  }

  async sendToSlicer(params: {
    project: string;
    file: string;
    source: string;
    language: DocumentLanguage;
    format?: "stl" | "step";
    printer?: string;
    process?: string;
    settings?: Record<string, unknown>;
  }): Promise<SendToSlicerResult> {
    return this.apiJson<SendToSlicerResult>(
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

  async listManyfoldModels(q?: string): Promise<ManyfoldModel[]> {
    const suffix = q ? `?q=${encodeURIComponent(q)}` : "";
    const res = await this.apiJson<{ models: ManyfoldModel[] }>(
      `/api/manyfold/models${suffix}`
    );
    return res.models;
  }

  async openManyfoldModel(manyfoldId: string): Promise<ProjectSummary> {
    return this.apiJson<ProjectSummary>(
      "/api/manyfold/open",
      jsonPost({ manyfold_id: manyfoldId })
    );
  }

  async syncPull(project: string): Promise<ProjectSummary> {
    return this.apiJson<ProjectSummary>(
      `/api/projects/${encodeURIComponent(project)}/sync/pull`,
      { method: "POST" }
    );
  }

  async syncPush(project: string): Promise<ProjectSummary> {
    return this.apiJson<ProjectSummary>(
      `/api/projects/${encodeURIComponent(project)}/sync/push`,
      { method: "POST" }
    );
  }

  async getChatInfo(): Promise<ChatInfo> {
    return this.apiJson<ChatInfo>("/api/chat/info");
  }

  async getProjectChat(project: string): Promise<ChatThread> {
    return this.apiJson<ChatThread>(
      `/api/projects/${encodeURIComponent(project)}/chat`
    );
  }

  async sendProjectChat(
    project: string,
    params: {
      prompt: string;
      active_file?: string;
      active_mode?: StudioMode;
      model?: string;
      session_id?: string | null;
    }
  ): Promise<ChatSendResponse> {
    return this.apiJson<ChatSendResponse>(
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

  async stopProjectChat(project: string): Promise<void> {
    await this.apiFetch(`/api/projects/${encodeURIComponent(project)}/chat/stop`, {
      method: "POST",
    });
  }

  async resetProjectChat(project: string): Promise<void> {
    await this.apiFetch(
      `/api/projects/${encodeURIComponent(project)}/chat/reset`,
      { method: "POST" }
    );
  }

  subscribeEvents(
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
}
