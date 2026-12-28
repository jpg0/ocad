import type { ApiClient } from "./ipc";
import type {
  DecodedRender,
  DocumentLanguage,
  ScadDiagnostic,
  SyncStatus,
} from "./types";

export const DEFAULT_OCAD_SOURCE = `cube ~size:(v 20. 20. 20.) ()
`;

export function languageForPath(path: string): DocumentLanguage {
  return path.toLowerCase().endsWith(".scad") ? "openscad" : "ocad";
}

export function isEditableCadFile(path: string): boolean {
  const lower = path.toLowerCase();
  return (
    lower.endsWith(".ocad") ||
    lower.endsWith(".ml") ||
    lower.endsWith(".scad")
  );
}

export function fileExtLabel(path: string): string {
  const idx = path.lastIndexOf(".");
  return idx >= 0 ? path.slice(idx).toLowerCase() : "";
}

export function pickInitialFile(files: string[]): string | null {
  if (files.length === 0) return null;
  const preferred = files.find((f) => isEditableCadFile(f));
  return preferred ?? files[0];
}

export function fileCacheKey(projectId: string, filePath: string): string {
  return `${projectId}:${filePath}`;
}

export interface DocumentControllerCallbacks {
  onDocumentOpened: (params: {
    projectId: string;
    filePath: string;
    contents: string;
    language: DocumentLanguage;
    badgeLabel: string;
    editable: boolean;
    cachedRender: DecodedRender | null;
  }) => void;
  onDocumentCleared: (params: { projectCleared: boolean }) => void;
  onDirtyChanged: () => void;
  onRenderStarted: () => void;
  onRenderSuccess: (render: DecodedRender, diagnostics: ScadDiagnostic[]) => void;
  onRenderError: (message: string) => void;
  onSyncStatusUpdated: (projectId: string, status: SyncStatus) => void;
  onLog: (level: "info" | "warn" | "error", text: string) => void;
  onFileReloaded: (filePath: string, contents: string, language: DocumentLanguage) => void;
}

export class DocumentController {
  private api: ApiClient;
  private callbacks: DocumentControllerCallbacks;

  activeProjectId: string | null = null;
  activeFilePath: string | null = null;
  source = DEFAULT_OCAD_SOURCE;
  savedSource = DEFAULT_OCAD_SOURCE;
  lastMtimeMs: number | null = null;
  dirty = false;
  tessellationDeg = 15;

  private lastRenderByFile = new Map<string, DecodedRender>();
  private renderSeq = 0;
  private renderDebounceTimer: number | null = null;
  private autoSaveTimer: number | null = null;
  private saveInFlight: Promise<void> | null = null;
  private indicatorTimer: number | null = null;
  private isRendering = false;

  constructor(api: ApiClient, callbacks: DocumentControllerCallbacks) {
    this.api = api;
    this.callbacks = callbacks;
  }

  private cancelTimers(): void {
    if (this.renderDebounceTimer !== null) {
      window.clearTimeout(this.renderDebounceTimer);
      this.renderDebounceTimer = null;
    }
    if (this.autoSaveTimer !== null) {
      window.clearTimeout(this.autoSaveTimer);
      this.autoSaveTimer = null;
    }
    if (this.indicatorTimer !== null) {
      window.clearTimeout(this.indicatorTimer);
      this.indicatorTimer = null;
    }
  }

  clearActiveDocument(options?: { clearProject?: boolean }): void {
    const projectCleared = Boolean(options?.clearProject);
    this.cancelTimers();
    this.renderSeq++;
    this.isRendering = false;
    if (projectCleared) {
      this.activeProjectId = null;
    }
    this.activeFilePath = null;
    this.source = "";
    this.savedSource = "";
    this.lastMtimeMs = null;
    this.dirty = false;
    this.callbacks.onDocumentCleared({ projectCleared });
  }

  deleteFileCache(projectId: string, filePath: string): void {
    this.lastRenderByFile.delete(fileCacheKey(projectId, filePath));
  }

  deleteProjectCache(projectId: string): void {
    const prefix = `${projectId}:`;
    for (const key of this.lastRenderByFile.keys()) {
      if (key.startsWith(prefix)) {
        this.lastRenderByFile.delete(key);
      }
    }
  }

  setTessellationDeg(deg: number): void {
    this.tessellationDeg = deg;
    this.scheduleRender(0);
  }

  async openFile(projectId: string, filePath: string): Promise<void> {
    if (
      this.activeProjectId === projectId &&
      this.activeFilePath &&
      this.activeFilePath !== filePath &&
      this.dirty
    ) {
      await this.flushAutoSave(false);
    }

    try {
      const content = await this.api.readProjectFile(projectId, filePath);
      if (this.activeProjectId !== projectId) return;

      this.activeFilePath = content.path;
      this.source = content.contents;
      this.savedSource = content.contents;
      this.lastMtimeMs = content.mtime_ms;
      this.dirty = false;

      const editable = isEditableCadFile(content.path);
      const language = editable ? languageForPath(content.path) : "ocad";
      const badgeLabel = editable
        ? language === "openscad"
          ? ".scad"
          : ".ocad"
        : fileExtLabel(content.path) || "file";
      const cachedRender = editable
        ? this.lastRenderByFile.get(fileCacheKey(projectId, content.path)) ?? null
        : null;

      this.callbacks.onDocumentOpened({
        projectId,
        filePath: content.path,
        contents: content.contents,
        language,
        badgeLabel,
        editable,
        cachedRender,
      });

      if (editable && !cachedRender) {
        this.scheduleRender(0);
      }
    } catch (err) {
      this.callbacks.onLog("error", `Failed to open ${filePath}: ${String(err)}`);
    }
  }

  onSourceChanged(nextSource: string): void {
    if (!this.activeProjectId || !this.activeFilePath) return;
    if (nextSource === this.source) return;

    this.source = nextSource;
    this.dirty = nextSource !== this.savedSource;
    this.callbacks.onDirtyChanged();

    if (isEditableCadFile(this.activeFilePath)) {
      this.scheduleRender(350);
    }
    this.scheduleAutoSave(500);
  }

  scheduleAutoSave(delayMs: number): void {
    if (this.autoSaveTimer !== null) {
      window.clearTimeout(this.autoSaveTimer);
    }
    this.autoSaveTimer = window.setTimeout(() => {
      this.autoSaveTimer = null;
      void this.flushAutoSave(false);
    }, delayMs);
  }

  async flushAutoSave(syncNow: boolean): Promise<void> {
    if (this.autoSaveTimer !== null) {
      window.clearTimeout(this.autoSaveTimer);
      this.autoSaveTimer = null;
    }

    const projectId = this.activeProjectId;
    const filePath = this.activeFilePath;
    if (!projectId || !filePath) return;
    if (!this.dirty && !syncNow) return;

    const contents = this.source;
    const runSave = async (): Promise<void> => {
      try {
        const res = await this.api.writeProjectFile(
          projectId,
          filePath,
          contents,
          syncNow
        );
        if (
          this.activeProjectId === projectId &&
          this.activeFilePath === filePath
        ) {
          this.lastMtimeMs = res.mtime_ms;
          if (this.source === contents) {
            this.savedSource = contents;
            this.dirty = false;
            this.callbacks.onDirtyChanged();
          }
        }
        this.callbacks.onSyncStatusUpdated(projectId, res.sync_status);
        if (syncNow) {
          this.callbacks.onLog(
            "info",
            `Saved ${filePath} (sync: ${res.sync_status})`
          );
        }
      } catch (err) {
        this.callbacks.onLog(
          "error",
          `Save failed for ${filePath}: ${String(err)}`
        );
      }
    };

    const previous = this.saveInFlight;
    const current = (previous ?? Promise.resolve()).then(runSave);
    this.saveInFlight = current;
    await current;
    if (this.saveInFlight === current) {
      this.saveInFlight = null;
    }
  }

  scheduleRender(delayMs: number): void {
    if (this.renderDebounceTimer !== null) {
      window.clearTimeout(this.renderDebounceTimer);
    }
    this.renderDebounceTimer = window.setTimeout(() => {
      this.renderDebounceTimer = null;
      void this.executeRender();
    }, delayMs);
  }

  async executeRender(): Promise<void> {
    const projectId = this.activeProjectId;
    const filePath = this.activeFilePath;
    if (!projectId || !filePath || !isEditableCadFile(filePath)) return;

    const language = languageForPath(filePath);
    const seq = ++this.renderSeq;
    this.isRendering = true;

    if (this.indicatorTimer !== null) {
      window.clearTimeout(this.indicatorTimer);
    }
    this.indicatorTimer = window.setTimeout(() => {
      if (this.isRendering && seq === this.renderSeq) {
        this.callbacks.onRenderStarted();
      }
    }, 150);

    try {
      const decoded = await this.api.renderModel({
        project: projectId,
        file: filePath,
        source: this.source,
        language,
        tessellationDeg: this.tessellationDeg,
      });
      if (
        seq !== this.renderSeq ||
        projectId !== this.activeProjectId ||
        filePath !== this.activeFilePath
      ) {
        return;
      }

      this.lastRenderByFile.set(fileCacheKey(projectId, filePath), decoded);
      this.callbacks.onRenderSuccess(decoded, decoded.meta.diagnostics);
      for (const deg of decoded.meta.degradations) {
        this.callbacks.onLog("warn", `[${deg.op}] ${deg.message}`);
      }
    } catch (err) {
      if (
        seq !== this.renderSeq ||
        projectId !== this.activeProjectId ||
        filePath !== this.activeFilePath
      ) {
        return;
      }
      const message = String(err);
      this.callbacks.onRenderError(message);
      this.callbacks.onLog("error", message);
    } finally {
      if (seq === this.renderSeq) {
        this.isRendering = false;
        if (this.indicatorTimer !== null) {
          window.clearTimeout(this.indicatorTimer);
          this.indicatorTimer = null;
        }
      }
    }
  }

  async reloadActiveFileFromEvent(
    projectId: string,
    filePath: string
  ): Promise<void> {
    try {
      const fresh = await this.api.readProjectFile(projectId, filePath);
      if (
        this.activeProjectId !== projectId ||
        this.activeFilePath !== filePath
      ) {
        return;
      }
      this.lastMtimeMs = fresh.mtime_ms;
      if (fresh.contents !== this.source) {
        this.source = fresh.contents;
        this.savedSource = fresh.contents;
        this.dirty = false;
        const language = languageForPath(filePath);
        this.callbacks.onFileReloaded(filePath, fresh.contents, language);
        if (isEditableCadFile(filePath)) {
          this.scheduleRender(0);
        }
        this.callbacks.onLog("info", `Reloaded ${filePath} from workspace`);
      }
    } catch {
    }
  }
}
