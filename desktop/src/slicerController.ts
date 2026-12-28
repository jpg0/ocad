import type { ApiClient } from "./ipc";
import type {
  DocumentLanguage,
  ProjectSummary,
  SendToSlicerResult,
} from "./types";
import type { SlicerOverrides, SlicerRefreshRequest } from "./chatStore";

export interface SlicerUiState {
  stale: boolean;
  inFlight: boolean;
  stripText: string;
}

export interface SendToSlicerRequest {
  projectId: string;
  filePath: string;
  source: string;
  language: DocumentLanguage;
  overrides?: SlicerOverrides;
  autoSlice?: boolean;
}

function sourceKey(projectId: string, filePath: string): string {
  return `${projectId}:${filePath}`;
}

export class SlicerController {
  private lastSentSourceByFile = new Map<string, string>();
  private slicerUrlByProject = new Map<string, string>();
  private pendingSlicerRefresh = new Map<string, SlicerRefreshRequest>();
  private slicerSyncInFlight = false;
  private localSyncProjectId: string | null = null;
  private suppressEchoByProject = new Map<
    string,
    { url: string; expiresAt: number }
  >();
  private autoSliceAttempt = 0;
  private currentSlicerUrl = "";

  get isSyncInFlight(): boolean {
    return this.slicerSyncInFlight;
  }

  get activeUrl(): string {
    return this.currentSlicerUrl;
  }

  isStale(
    projectId: string | null,
    filePath: string | null,
    source: string,
    isEditable: boolean
  ): boolean {
    if (!projectId || !filePath || !isEditable) return false;
    const lastSent = this.lastSentSourceByFile.get(sourceKey(projectId, filePath));
    if (lastSent === undefined) return false;
    return lastSent !== source;
  }

  getUiState(
    project: ProjectSummary | null,
    filePath: string | null,
    source: string,
    isEditable: boolean
  ): SlicerUiState {
    const stale = this.isStale(project?.id ?? null, filePath, source, isEditable);
    let stripText = "PancakeSlicer workspace";
    if (this.slicerSyncInFlight) {
      stripText = "Sending model to Slicer…";
    } else if (stale) {
      stripText = "Design changed — Re-sync to Slicer";
    } else if (project?.pancake_project_id) {
      stripText = `Slicer project: ${project.pancake_project_id}`;
    }
    return {
      stale,
      inFlight: this.slicerSyncInFlight,
      stripText,
    };
  }

  targetUrlForProject(project: ProjectSummary | null): string {
    const cachedUrl = project
      ? this.slicerUrlByProject.get(project.id)
      : undefined;
    return (
      cachedUrl ??
      (project?.pancake_project_id
        ? `/slicer/p/${encodeURIComponent(project.pancake_project_id)}`
        : "/slicer/")
    );
  }

  syncFrameUrl(project: ProjectSummary | null): {
    url: string;
    changed: boolean;
  } {
    const url = this.targetUrlForProject(project);
    const changed = this.currentSlicerUrl !== url;
    if (changed) {
      this.currentSlicerUrl = url;
    }
    return { url, changed };
  }

  shouldAutoSend(
    project: ProjectSummary | null,
    filePath: string | null,
    isEditable: boolean,
    pancakeConfigured: boolean
  ): boolean {
    if (!pancakeConfigured) return false;
    if (this.slicerSyncInFlight) return false;
    if (!project || !filePath || !isEditable) return false;
    if (this.pendingSlicerRefresh.has(project.id)) return false;
    if (project.pancake_project_id || this.slicerUrlByProject.has(project.id)) {
      return false;
    }
    return true;
  }

  hasPendingSlicerRefresh(projectId: string): boolean {
    return this.pendingSlicerRefresh.has(projectId);
  }

  queuePendingSlicerRefresh(
    projectId: string,
    request: SlicerRefreshRequest
  ): void {
    const existing = this.pendingSlicerRefresh.get(projectId);
    this.pendingSlicerRefresh.set(projectId, {
      pancakeProjectId: request.pancakeProjectId ?? existing?.pancakeProjectId,
      autoSlice: Boolean(existing?.autoSlice || request.autoSlice),
    });
  }

  clearPendingSlicerRefresh(projectId: string): void {
    this.pendingSlicerRefresh.delete(projectId);
  }

  consumePendingSlicerRefresh(
    projectId: string
  ): SlicerRefreshRequest | undefined {
    const pending = this.pendingSlicerRefresh.get(projectId);
    this.pendingSlicerRefresh.delete(projectId);
    return pending;
  }

  recordSent(
    projectId: string,
    filePath: string | null,
    source: string,
    slicerUrl: string
  ): void {
    this.slicerUrlByProject.set(projectId, slicerUrl);
    if (filePath) {
      this.lastSentSourceByFile.set(sourceKey(projectId, filePath), source);
    }
  }

  recordSlicerUpdated(
    projectId: string,
    filePath: string | null,
    source: string,
    slicerUrl: string,
    isActiveProject: boolean
  ): void {
    this.slicerUrlByProject.set(projectId, slicerUrl);
    if (isActiveProject) {
      if (filePath) {
        this.lastSentSourceByFile.set(sourceKey(projectId, filePath), source);
      }
      this.currentSlicerUrl = slicerUrl;
    }
  }

  nextAutoSliceAttempt(): number {
    return ++this.autoSliceAttempt;
  }

  isCurrentAutoSliceAttempt(attempt: number): boolean {
    return attempt === this.autoSliceAttempt;
  }

  deleteFile(projectId: string, filePath: string): void {
    this.lastSentSourceByFile.delete(sourceKey(projectId, filePath));
  }

  shouldReloadFrameOnSlicerUpdated(
    projectId: string,
    slicerUrl: string
  ): boolean {
    if (this.localSyncProjectId === projectId) {
      return false;
    }
    const echo = this.suppressEchoByProject.get(projectId);
    if (echo) {
      this.suppressEchoByProject.delete(projectId);
      if (echo.url === slicerUrl && Date.now() <= echo.expiresAt) {
        return false;
      }
    }
    return true;
  }

  deleteProject(projectId: string): void {
    this.slicerUrlByProject.delete(projectId);
    this.pendingSlicerRefresh.delete(projectId);
    this.suppressEchoByProject.delete(projectId);
    const prefix = `${projectId}:`;
    for (const key of this.lastSentSourceByFile.keys()) {
      if (key.startsWith(prefix)) {
        this.lastSentSourceByFile.delete(key);
      }
    }
  }

  async send(
    api: ApiClient,
    req: SendToSlicerRequest,
    callbacks: {
      beforeSend?: () => Promise<void>;
      onStateChange?: () => void;
    }
  ): Promise<SendToSlicerResult | null> {
    if (this.slicerSyncInFlight) return null;
    this.slicerSyncInFlight = true;
    this.localSyncProjectId = req.projectId;
    callbacks.onStateChange?.();
    try {
      await callbacks.beforeSend?.();
      const res = await api.sendToSlicer({
        project: req.projectId,
        file: req.filePath,
        source: req.source,
        language: req.language,
        format: "stl",
        printer: req.overrides?.printer,
        process: req.overrides?.process,
        settings: req.overrides?.settings,
      });
      this.recordSent(req.projectId, req.filePath, req.source, res.slicer_url);
      if (res.pancake_project_id) {
        this.suppressEchoByProject.set(req.projectId, {
          url: res.slicer_url,
          expiresAt: Date.now() + 5000,
        });
      }
      return res;
    } finally {
      this.slicerSyncInFlight = false;
      this.localSyncProjectId = null;
      callbacks.onStateChange?.();
    }
  }

  setCurrentUrl(url: string): void {
    this.currentSlicerUrl = url;
  }
}
