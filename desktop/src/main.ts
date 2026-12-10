import "./styles.css";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import { CodeEditor } from "./editor";
import {
  checkFileMtime,
  convertScadToOcad,
  exportStep,
  exportStl,
  getChatHarnesses,
  getRecentFiles,
  loadChatThread,
  normalizeChatEvent,
  openInOrcaSlicer,
  readDocument,
  recordRecentFile,
  renderModel,
  sendChatMessage,
  writeDocument,
} from "./ipc";
import { renderMarkdown } from "./markdown";
import type {
  ChatHarnessInfo,
  ChatMessage,
  DocumentLanguage,
  DocumentTab,
  ViewPreset,
} from "./types";
import { CadViewport } from "./viewport";

const DEFAULT_OCAD_SOURCE = `cube ~size:(v 20. 20. 20.) ()
-- cylinder ~radius:5. ~height:40. ()
`;

const DEFAULT_SCAD_SOURCE = `difference() {
  union() {
    cube([30, 20, 6], center = true);
    translate([0, 0, 7])
      cylinder(h = 14, r = 6, center = true, $fn = 48);
  }
  cylinder(h = 24, r = 3, center = true, $fn = 36);
}
`;

function languageForPath(path: string): DocumentLanguage {
  return path.toLowerCase().endsWith(".scad") ? "openscad" : "ocad";
}

function basename(path: string): string {
  const parts = path.split(/[/\\]/);
  return parts[parts.length - 1] || path;
}

const CHAT_HARNESS_STORAGE_KEY = "ocad.chat.harness";
const CHAT_MODEL_STORAGE_PREFIX = "ocad.chat.model.";

function readStorage(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function writeStorage(key: string, value: string): void {
  try {
    window.localStorage.setItem(key, value);
  } catch {
  }
}

class OcadApp {
  private tabs: DocumentTab[] = [];
  private activeTabId = "";
  private nextUntitled = 1;
  private tessellationDeg = 15;
  private axesVisible = true;
  private compassVisible = true;
  private consoleOpen = false;
  private leftMode: "code" | "chat" = "code";
  private chatHarnesses: ChatHarnessInfo[] = [];
  private chatStateByTab = new Map<
    string,
    {
      sessionId: string | null;
      harnessId: string | null;
      messages: ChatMessage[];
      streaming: boolean;
    }
  >();
  private consoleLogs: Array<{ level: "info" | "warn" | "error"; text: string }> =
    [];
  private renderSeq = 0;
  private debounceTimer: number | null = null;
  private indicatorTimer: number | null = null;
  private isRendering = false;

  private editor!: CodeEditor;
  private viewport!: CadViewport;

  private tabsBar!: HTMLElement;
  private langBadge!: HTMLElement;
  private editorHost!: HTMLElement;
  private chatPane!: HTMLElement;
  private chatHarnessSelect!: HTMLSelectElement;
  private chatModelSelect!: HTMLSelectElement;
  private chatNotice!: HTMLElement;
  private chatMessagesEl!: HTMLElement;
  private chatInput!: HTMLTextAreaElement;
  private chatSendBtn!: HTMLButtonElement;
  private modeCodeBtn!: HTMLButtonElement;
  private modeChatBtn!: HTMLButtonElement;
  private statusBar!: HTMLElement;
  private consolePane!: HTMLElement;
  private consoleBody!: HTMLElement;
  private tessSelect!: HTMLSelectElement;
  private orcaslicerBtn!: HTMLButtonElement;
  private orthoBtn!: HTMLButtonElement;
  private axesBtn!: HTMLButtonElement;
  private compassBtn!: HTMLButtonElement;
  private consoleBtn!: HTMLButtonElement;
  private measurementsBadge!: HTMLElement;

  async init(): Promise<void> {
    this.buildDOM();

    const first = this.createTab("ocad");
    this.tabs.push(first);
    this.activeTabId = first.id;

    this.editor = new CodeEditor(
      this.editorHost,
      first.source,
      first.language,
      (source) => this.onSourceChanged(source)
    );

    const viewportHost = document.getElementById("viewport-pane")!;
    this.viewport = new CadViewport(viewportHost);

    void listen<string>("menu-action", (event) => {
      this.handleMenuAction(event.payload);
    });

    void listen<string>("open-recent-file", (event) => {
      void this.openPath(event.payload);
    });

    void listen<unknown>("chat-event", (event) => {
      this.handleChatEvent(event.payload);
    });

    this.setupSplitter();
    this.setupKeyboardShortcuts();
    this.renderTabs();
    this.updateToolbarState();
    this.updateChatUI();
    void this.loadChatHarnesses();
    await this.resumeMostRecent();
    this.scheduleRender(0);
    window.setInterval(() => void this.pollAutoReload(), 1000);
  }

  private async resumeMostRecent(): Promise<void> {
    try {
      const recent = await getRecentFiles();
      for (const path of recent) {
        try {
          const contents = await readDocument(path);
          const mtime = await checkFileMtime(path);
          const tab = this.createTab(
            languageForPath(path),
            path,
            contents,
            mtime
          );
          if (
            this.tabs.length === 1 &&
            this.tabs[0].filePath === null &&
            !this.tabs[0].dirty
          ) {
            this.tabs[0] = tab;
          } else {
            this.tabs.push(tab);
          }
          this.switchTab(tab.id);
          return;
        } catch {
        }
      }
    } catch {
    }
  }

  private buildDOM(): void {
    const root = document.getElementById("app")!;
    root.innerHTML = `
      <div class="shell">
        <div class="toolbar">
          <div class="segmented-control">
            <button id="btn-mode-code" class="active">Code</button>
            <button id="btn-mode-chat" title="Toggle Chat (Cmd/Ctrl+Shift+C)">Chat</button>
          </div>
          <div class="toolbar-spacer"></div>
          <div class="toolbar-group">
            <label>Tessellation <select id="select-tess">
              <option value="30">Coarse (30°)</option>
              <option value="15" selected>Preview (15°)</option>
              <option value="5">Fine (5°)</option>
              <option value="2">Exact (2°)</option>
            </select></label>
            <button id="btn-orcaslicer" title="Open in OrcaSlicer">OrcaSlicer</button>
            <button id="btn-console">Console</button>
          </div>
        </div>
        <div class="tabs-bar" id="tabs-bar"></div>
        <div class="workspace">
          <div class="editor-pane" id="editor-pane">
            <div class="lang-badge" id="lang-badge">.ocad</div>
            <div class="editor-host" id="editor-host"></div>
            <div class="chat-pane hidden" id="chat-pane">
              <div class="chat-header">
                <label class="chat-header-field">
                  <span>Harness</span>
                  <select id="select-chat-harness"></select>
                </label>
                <label class="chat-header-field">
                  <span>Model</span>
                  <select id="select-chat-model"></select>
                </label>
              </div>
              <div class="chat-notice hidden" id="chat-notice">
                Save this file first to chat about it.
              </div>
              <div class="chat-messages" id="chat-messages"></div>
              <div class="chat-input-row">
                <textarea
                  class="chat-input"
                  id="chat-input"
                  rows="2"
                  placeholder="Ask AI to modify this model... (Enter to send, Shift/Option+Enter for newline)"
                ></textarea>
                <button id="btn-chat-send">Send</button>
              </div>
            </div>
          </div>
          <div class="splitter" id="splitter"></div>
          <div class="viewport-pane" id="viewport-pane">
            <div class="viewport-measurements hidden" id="viewport-measurements"></div>
            <div class="viewport-controls">
              <button data-preset="iso">Iso</button>
              <button data-preset="top">Top</button>
              <button data-preset="front">Front</button>
              <button data-preset="right">Right</button>
              <button id="btn-fit" title="View All (Cmd/Ctrl+Shift+A)">Fit</button>
              <button id="btn-ortho">Ortho</button>
              <button id="btn-axes" class="active">Axes</button>
              <button id="btn-compass" class="active">Compass</button>
            </div>
          </div>
        </div>
        <div class="console-pane hidden" id="console-pane">
          <div class="console-header">
            <span>Console &amp; Diagnostics</span>
            <button id="btn-console-clear">Clear</button>
          </div>
          <div class="console-body" id="console-body"></div>
        </div>
        <div class="statusbar" id="statusbar">Ready</div>
      </div>
    `;

    this.tabsBar = document.getElementById("tabs-bar")!;
    this.langBadge = document.getElementById("lang-badge")!;
    this.editorHost = document.getElementById("editor-host")!;
    this.chatPane = document.getElementById("chat-pane")!;
    this.chatHarnessSelect = document.getElementById(
      "select-chat-harness"
    ) as HTMLSelectElement;
    this.chatModelSelect = document.getElementById(
      "select-chat-model"
    ) as HTMLSelectElement;
    this.chatNotice = document.getElementById("chat-notice")!;
    this.chatMessagesEl = document.getElementById("chat-messages")!;
    this.chatInput = document.getElementById("chat-input") as HTMLTextAreaElement;
    this.chatSendBtn = document.getElementById(
      "btn-chat-send"
    ) as HTMLButtonElement;
    this.modeCodeBtn = document.getElementById(
      "btn-mode-code"
    ) as HTMLButtonElement;
    this.modeChatBtn = document.getElementById(
      "btn-mode-chat"
    ) as HTMLButtonElement;
    this.statusBar = document.getElementById("statusbar")!;
    this.consolePane = document.getElementById("console-pane")!;
    this.consoleBody = document.getElementById("console-body")!;
    this.tessSelect = document.getElementById(
      "select-tess"
    ) as HTMLSelectElement;
    this.orcaslicerBtn = document.getElementById(
      "btn-orcaslicer"
    ) as HTMLButtonElement;
    this.orthoBtn = document.getElementById("btn-ortho") as HTMLButtonElement;
    this.axesBtn = document.getElementById("btn-axes") as HTMLButtonElement;
    this.compassBtn = document.getElementById(
      "btn-compass"
    ) as HTMLButtonElement;
    this.consoleBtn = document.getElementById(
      "btn-console"
    ) as HTMLButtonElement;
    this.measurementsBadge = document.getElementById("viewport-measurements")!;

    this.modeCodeBtn.addEventListener("click", () => this.setLeftMode("code"));
    this.modeChatBtn.addEventListener("click", () => this.setLeftMode("chat"));

    this.chatSendBtn.addEventListener("click", () => void this.handleChatSend());
    this.chatInput.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && !e.shiftKey && !e.altKey && !e.metaKey && !e.ctrlKey) {
        e.preventDefault();
        void this.handleChatSend();
      }
    });

    this.chatHarnessSelect.addEventListener("change", () => {
      const harnessId = this.chatHarnessSelect.value;
      writeStorage(CHAT_HARNESS_STORAGE_KEY, harnessId);
      this.populateModelSelect(harnessId);
      this.updateChatUI();
      void this.restoreChatThreadForTab(this.activeTabId);
    });

    this.chatModelSelect.addEventListener("change", () => {
      const harnessId = this.chatHarnessSelect.value;
      if (harnessId) {
        writeStorage(
          CHAT_MODEL_STORAGE_PREFIX + harnessId,
          this.chatModelSelect.value
        );
      }
    });

    this.orcaslicerBtn.addEventListener(
      "click",
      () => void this.handleOpenInOrcaSlicer()
    );

    this.tessSelect.addEventListener("change", () => {
      this.tessellationDeg = Number(this.tessSelect.value);
      this.scheduleRender(0);
    });

    document.querySelectorAll("[data-preset]").forEach((el) => {
      el.addEventListener("click", () => {
        const preset = (el as HTMLElement).dataset.preset as ViewPreset;
        this.viewport.applyPreset(preset);
      });
    });

    document
      .getElementById("btn-fit")!
      .addEventListener("click", () => this.viewport.fitToMesh());

    this.orthoBtn.addEventListener("click", () => this.toggleOrtho());
    this.axesBtn.addEventListener("click", () => this.toggleAxes());
    this.compassBtn.addEventListener("click", () => this.toggleCompass());
    this.consoleBtn.addEventListener("click", () => this.toggleConsole());

    document
      .getElementById("btn-console-clear")!
      .addEventListener("click", () => {
        this.consoleLogs = [];
        this.consoleBody.innerHTML = "";
      });
  }

  private toggleOrtho(): void {
    const ortho = this.viewport.toggleProjection();
    this.orthoBtn.classList.toggle("active", ortho);
  }

  private toggleAxes(): void {
    this.axesVisible = !this.axesVisible;
    this.viewport.setAxesVisible(this.axesVisible);
    this.axesBtn.classList.toggle("active", this.axesVisible);
  }

  private toggleCompass(): void {
    this.compassVisible = !this.compassVisible;
    this.viewport.setCompassVisible(this.compassVisible);
    this.compassBtn.classList.toggle("active", this.compassVisible);
  }

  private toggleConsole(): void {
    this.consoleOpen = !this.consoleOpen;
    this.consolePane.classList.toggle("hidden", !this.consoleOpen);
    this.consoleBtn.classList.toggle("active", this.consoleOpen);
  }

  private setLeftMode(mode: "code" | "chat"): void {
    this.leftMode = mode;
    const isChat = mode === "chat";
    this.editorHost.classList.toggle("hidden", isChat);
    this.langBadge.classList.toggle("hidden", isChat);
    this.chatPane.classList.toggle("hidden", !isChat);
    this.modeCodeBtn.classList.toggle("active", !isChat);
    this.modeChatBtn.classList.toggle("active", isChat);
    if (isChat) {
      this.updateChatUI();
      if (!this.chatInput.disabled) {
        this.chatInput.focus();
      }
    }
  }

  private toggleChat(): void {
    this.setLeftMode(this.leftMode === "chat" ? "code" : "chat");
  }

  private handleMenuAction(action: string): void {
    switch (action) {
      case "file-new-ocad":
        this.openNewTab("ocad");
        break;
      case "file-new-scad":
        this.openNewTab("openscad");
        break;
      case "file-open":
        void this.openFileDialog();
        break;
      case "file-save":
        void this.saveActiveTab(false);
        break;
      case "file-save-as":
        void this.saveActiveTab(true);
        break;
      case "file-export-stl":
        void this.handleExportStl();
        break;
      case "file-export-step":
        void this.handleExportStep();
        break;
      case "file-convert-ocad":
        void this.handleConvertToOcad();
        break;
      case "file-orcaslicer":
        void this.handleOpenInOrcaSlicer();
        break;
      case "file-close-tab":
        this.closeTab(this.activeTabId);
        break;
      case "view-iso":
        this.viewport.applyPreset("iso");
        break;
      case "view-top":
        this.viewport.applyPreset("top");
        break;
      case "view-front":
        this.viewport.applyPreset("front");
        break;
      case "view-right":
        this.viewport.applyPreset("right");
        break;
      case "view-fit":
        this.viewport.fitToMesh();
        break;
      case "view-ortho":
        this.toggleOrtho();
        break;
      case "view-axes":
        this.toggleAxes();
        break;
      case "view-compass":
        this.toggleCompass();
        break;
      case "view-console":
        this.toggleConsole();
        break;
      case "view-chat":
        this.toggleChat();
        break;
    }
  }

  private setupSplitter(): void {
    const splitter = document.getElementById("splitter")!;
    const editorPane = document.getElementById("editor-pane")!;
    let dragging = false;

    splitter.addEventListener("mousedown", () => {
      dragging = true;
      document.body.style.cursor = "col-resize";
    });

    window.addEventListener("mousemove", (e) => {
      if (!dragging) return;
      const total = splitter.parentElement!.clientWidth;
      const clamped = Math.max(240, Math.min(total - 240, e.clientX));
      editorPane.style.width = `${(clamped / total) * 100}%`;
    });

    window.addEventListener("mouseup", () => {
      if (!dragging) return;
      dragging = false;
      document.body.style.cursor = "";
    });
  }

  private setupKeyboardShortcuts(): void {
    window.addEventListener("keydown", (e) => {
      const mod = e.metaKey || e.ctrlKey;
      if (!mod) return;
      const key = e.key.toLowerCase();
      if (key === "s" && e.shiftKey) {
        e.preventDefault();
        void this.saveActiveTab(true);
      } else if (key === "s") {
        e.preventDefault();
        void this.saveActiveTab(false);
      } else if (key === "o") {
        e.preventDefault();
        void this.openFileDialog();
      } else if (key === "t") {
        e.preventDefault();
        this.openNewTab(e.shiftKey ? "openscad" : "ocad");
      } else if (key === "w") {
        e.preventDefault();
        this.closeTab(this.activeTabId);
      } else if (key === "a" && e.shiftKey) {
        e.preventDefault();
        this.viewport.fitToMesh();
      } else if (key === "c" && e.shiftKey) {
        e.preventDefault();
        this.toggleChat();
      }
    });
  }

  private activeTab(): DocumentTab {
    return this.tabs.find((t) => t.id === this.activeTabId) ?? this.tabs[0];
  }

  private createTab(
    language: DocumentLanguage,
    filePath: string | null = null,
    source?: string,
    mtimeMs: number | null = null
  ): DocumentTab {
    const ext = language === "openscad" ? ".scad" : ".ocad";
    const initialSource =
      source ?? (language === "openscad" ? DEFAULT_SCAD_SOURCE : DEFAULT_OCAD_SOURCE);
    const title = filePath
      ? basename(filePath)
      : `Untitled-${this.nextUntitled++}${ext}`;
    return {
      id: crypto.randomUUID(),
      title,
      language,
      filePath,
      source: initialSource,
      savedSource: filePath ? initialSource : "",
      dirty: filePath === null,
      lastMtimeMs: mtimeMs,
      lastRender: null,
      lastError: null,
    };
  }

  private openNewTab(language: DocumentLanguage): void {
    const tab = this.createTab(language);
    this.tabs.push(tab);
    this.switchTab(tab.id);
  }

  private switchTab(id: string): void {
    this.activeTabId = id;
    const tab = this.activeTab();
    this.editor.setDocument(tab.source, tab.language);
    this.renderTabs();
    this.updateToolbarState();
    this.updateChatUI();
    void this.restoreChatThreadForTab(tab.id);
    if (tab.lastRender) {
      this.viewport.setMesh(tab.lastRender.positions, tab.lastRender.indices);
      this.updateMeasurements();
      this.updateStatusSuccess(tab);
    } else {
      this.measurementsBadge.classList.add("hidden");
      this.scheduleRender(0);
    }
  }

  private closeTab(id: string): void {
    if (this.tabs.length <= 1) return;
    const idx = this.tabs.findIndex((t) => t.id === id);
    if (idx < 0) return;
    this.tabs.splice(idx, 1);
    this.chatStateByTab.delete(id);
    if (this.activeTabId === id) {
      const next = this.tabs[Math.min(idx, this.tabs.length - 1)];
      this.switchTab(next.id);
    } else {
      this.renderTabs();
    }
  }

  private renderTabs(): void {
    this.tabsBar.innerHTML = "";
    for (const tab of this.tabs) {
      const el = document.createElement("div");
      el.className = `tab${tab.id === this.activeTabId ? " active" : ""}`;
      el.addEventListener("click", () => this.switchTab(tab.id));

      if (tab.dirty) {
        const dot = document.createElement("span");
        dot.className = "tab-dirty";
        el.appendChild(dot);
      }

      const label = document.createElement("span");
      label.textContent = tab.title;
      el.appendChild(label);

      if (this.tabs.length > 1) {
        const closeBtn = document.createElement("button");
        closeBtn.className = "tab-close";
        closeBtn.textContent = "×";
        closeBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          this.closeTab(tab.id);
        });
        el.appendChild(closeBtn);
      }

      this.tabsBar.appendChild(el);
    }
  }

  private updateToolbarState(): void {
    const tab = this.activeTab();
    this.langBadge.textContent = tab.language === "openscad" ? ".scad" : ".ocad";
  }

  private onSourceChanged(source: string): void {
    const tab = this.activeTab();
    tab.source = source;
    tab.dirty = tab.filePath === null || source !== tab.savedSource;
    this.renderTabs();
    this.scheduleRender(350);
  }

  private scheduleRender(delayMs: number): void {
    if (this.debounceTimer !== null) {
      window.clearTimeout(this.debounceTimer);
    }
    this.debounceTimer = window.setTimeout(() => {
      this.debounceTimer = null;
      void this.executeRender();
    }, delayMs);
  }

  private async executeRender(): Promise<void> {
    const tab = this.activeTab();
    const seq = ++this.renderSeq;
    this.isRendering = true;

    if (this.indicatorTimer !== null) {
      window.clearTimeout(this.indicatorTimer);
    }
    this.indicatorTimer = window.setTimeout(() => {
      if (this.isRendering && seq === this.renderSeq) {
        this.statusBar.className = "statusbar";
        this.statusBar.textContent =
          "rendering… the viewport still shows the previous mesh";
      }
    }, 150);

    try {
      const decoded = await renderModel({
        source: tab.source,
        language: tab.language,
        filePath: tab.filePath,
        tessellationDeg: this.tessellationDeg,
      });
      if (seq !== this.renderSeq || tab.id !== this.activeTabId) return;

      tab.lastRender = decoded;
      tab.lastError = null;
      this.viewport.setMesh(decoded.positions, decoded.indices);
      this.updateMeasurements();
      this.editor.setDiagnostics(decoded.meta.diagnostics);
      this.updateStatusSuccess(tab);

      for (const deg of decoded.meta.degradations) {
        this.log("warn", `[${deg.op}] ${deg.message}`);
      }
    } catch (err) {
      if (seq !== this.renderSeq || tab.id !== this.activeTabId) return;
      const message = String(err);
      tab.lastError = message;
      this.updateStatusError(message);
      this.log("error", message);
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

  private updateStatusSuccess(tab: DocumentTab): void {
    const render = tab.lastRender;
    if (!render) return;
    const { meta } = render;
    const degraded = meta.fidelity !== "analytic" || meta.degradations.length > 0;
    this.statusBar.className = `statusbar${degraded ? " degraded" : ""}`;
    const pillClass = degraded ? "degraded" : "analytic";
    const degSummary =
      meta.degradations.length > 0
        ? ` · ${meta.degradations[0].message}`
        : "";
    this.statusBar.innerHTML = `
      <span class="fidelity-pill ${pillClass}">${meta.fidelity}</span>
      <span>${meta.backend}</span>
      <span>${meta.triangles.toLocaleString()} tris (${meta.vertices.toLocaleString()} verts)</span>
      <span>${meta.elapsed_ms.toFixed(1)} ms</span>
      <span>${degSummary}</span>
    `;
  }

  private updateStatusError(message: string): void {
    this.statusBar.className = "statusbar error";
    this.statusBar.innerHTML = `
      <span class="fidelity-pill error">error</span>
      <span>${this.escapeHtml(message)}</span>
    `;
  }

  private escapeHtml(text: string): string {
    const div = document.createElement("div");
    div.textContent = text;
    return div.innerHTML;
  }

  private log(level: "info" | "warn" | "error", text: string): void {
    this.consoleLogs.push({ level, text });
    const row = document.createElement("div");
    row.className = `console-line ${level}`;
    row.textContent = text;
    this.consoleBody.appendChild(row);
    this.consoleBody.scrollTop = this.consoleBody.scrollHeight;
  }

  private async openFileDialog(): Promise<void> {
    const selected = await open({
      multiple: false,
      filters: [
        { name: "OCAD / OpenSCAD", extensions: ["ocad", "ml", "scad"] },
      ],
    });
    if (!selected || typeof selected !== "string") return;
    await this.openPath(selected);
  }

  private async openPath(path: string): Promise<void> {
    const existing = this.tabs.find((t) => t.filePath === path);
    if (existing) {
      this.switchTab(existing.id);
      void recordRecentFile(path);
      return;
    }

    try {
      const contents = await readDocument(path);
      const mtime = await checkFileMtime(path);
      const tab = this.createTab(
        languageForPath(path),
        path,
        contents,
        mtime
      );
      this.tabs.push(tab);
      this.switchTab(tab.id);
      void recordRecentFile(path);
    } catch (err) {
      this.log("error", `Failed to open ${path}: ${String(err)}`);
    }
  }

  private async saveActiveTab(forceSaveAs: boolean): Promise<void> {
    const tab = this.activeTab();
    let targetPath = forceSaveAs ? null : tab.filePath;
    if (!targetPath) {
      const ext = tab.language === "openscad" ? "scad" : "ocad";
      const chosen = await save({
        defaultPath: tab.title,
        filters: [{ name: "Model", extensions: [ext] }],
      });
      if (!chosen) return;
      targetPath = chosen;
    }

    const previousPath = tab.filePath;
    await writeDocument(targetPath, tab.source);
    tab.filePath = targetPath;
    tab.title = basename(targetPath);
    tab.language = languageForPath(targetPath);
    tab.savedSource = tab.source;
    tab.dirty = false;
    tab.lastMtimeMs = await checkFileMtime(targetPath);
    this.editor.setLanguage(tab.language);
    this.renderTabs();
    this.updateToolbarState();
    if (previousPath !== targetPath) {
      const state = this.getChatState(tab.id);
      if (!state.streaming) {
        state.sessionId = null;
        state.harnessId = null;
        state.messages = [];
      }
      void this.restoreChatThreadForTab(tab.id);
    }
    this.updateChatUI();
    void recordRecentFile(targetPath);
    this.log("info", `Saved ${targetPath}`);
  }

  private async handleExportStl(): Promise<void> {
    const tab = this.activeTab();
    const outPath = await save({
      defaultPath: tab.title.replace(/\.(ocad|ml|scad)$/i, "") + ".stl",
      filters: [{ name: "Binary STL", extensions: ["stl"] }],
    });
    if (!outPath) return;

    try {
      const res = await exportStl({
        source: tab.source,
        language: tab.language,
        filePath: tab.filePath,
        outPath,
      });
      this.log(
        "info",
        `Exported STL (${res.triangles.toLocaleString()} tris via ${res.backend}) to ${outPath}`
      );
    } catch (err) {
      this.log("error", `STL export failed: ${String(err)}`);
    }
  }

  private async handleExportStep(): Promise<void> {
    const tab = this.activeTab();
    const outPath = await save({
      defaultPath: tab.title.replace(/\.(ocad|ml|scad)$/i, "") + ".step",
      filters: [{ name: "STEP", extensions: ["step", "stp"] }],
    });
    if (!outPath) return;

    try {
      const res = await exportStep({
        source: tab.source,
        language: tab.language,
        filePath: tab.filePath,
        outPath,
      });
      this.log("info", `Exported STEP via ${res.backend} to ${outPath}`);
    } catch (err) {
      this.log("error", `STEP export failed: ${String(err)}`);
    }
  }

  private async handleOpenInOrcaSlicer(): Promise<void> {
    const tab = this.activeTab();
    this.orcaslicerBtn.disabled = true;
    try {
      const outPath = await openInOrcaSlicer({
        source: tab.source,
        language: tab.language,
        filePath: tab.filePath,
        documentName: tab.title,
      });
      this.log("info", `Opened in OrcaSlicer (${outPath})`);
    } catch (err) {
      this.log("error", `Open in OrcaSlicer failed: ${String(err)}`);
    } finally {
      this.orcaslicerBtn.disabled = false;
    }
  }

  private async handleConvertToOcad(): Promise<void> {
    const tab = this.activeTab();
    if (tab.language !== "openscad") return;
    try {
      const ml = await convertScadToOcad({
        source: tab.source,
        filePath: tab.filePath,
      });
      const converted = this.createTab("ocad", null, ml, null);
      converted.title = tab.title.replace(/\.scad$/i, "") + ".ocad";
      this.tabs.push(converted);
      this.switchTab(converted.id);
    } catch (err) {
      this.log("error", `Convert to OCAD failed: ${String(err)}`);
    }
  }

  private async pollAutoReload(): Promise<void> {
    const tab = this.activeTab();
    if (!tab.filePath || tab.dirty) return;
    try {
      const mtime = await checkFileMtime(tab.filePath);
      if (mtime !== null && tab.lastMtimeMs !== null && mtime > tab.lastMtimeMs) {
        const fresh = await readDocument(tab.filePath);
        tab.lastMtimeMs = mtime;
        if (fresh !== tab.source) {
          tab.source = fresh;
          tab.savedSource = fresh;
          this.editor.setDocument(fresh, tab.language);
          this.scheduleRender(0);
          this.log("info", `Reloaded ${tab.title} from disk`);
        }
      }
    } catch {
    }
  }

  private updateMeasurements(): void {
    const dims = this.viewport.getMeshDimensions();
    if (!dims) {
      this.measurementsBadge.classList.add("hidden");
      this.measurementsBadge.textContent = "";
      return;
    }
    this.measurementsBadge.textContent = `${dims.x.toFixed(1)} × ${dims.y.toFixed(1)} × ${dims.z.toFixed(1)} mm`;
    this.measurementsBadge.classList.remove("hidden");
  }

  private async loadChatHarnesses(): Promise<void> {
    try {
      this.chatHarnesses = await getChatHarnesses();
    } catch (err) {
      this.log("error", `Failed to load chat harnesses: ${String(err)}`);
      this.chatHarnesses = [];
    }

    this.chatHarnessSelect.innerHTML = "";
    for (const h of this.chatHarnesses) {
      const opt = document.createElement("option");
      opt.value = h.id;
      opt.disabled = !h.available;
      opt.textContent = h.available
        ? h.display_name
        : `${h.display_name} (not installed)`;
      this.chatHarnessSelect.appendChild(opt);
    }

    const savedHarness = readStorage(CHAT_HARNESS_STORAGE_KEY);
    const chosen =
      this.chatHarnesses.find((h) => h.id === savedHarness && h.available) ??
      this.chatHarnesses.find((h) => h.available) ??
      this.chatHarnesses[0];

    if (chosen) {
      this.chatHarnessSelect.value = chosen.id;
      this.populateModelSelect(chosen.id);
    } else {
      this.chatModelSelect.innerHTML = "";
    }

    this.updateChatUI();
    void this.restoreChatThreadForTab(this.activeTabId);
  }

  private populateModelSelect(harnessId: string): void {
    const harness = this.chatHarnesses.find((h) => h.id === harnessId);
    this.chatModelSelect.innerHTML = "";
    if (!harness || harness.models.length === 0) {
      const opt = document.createElement("option");
      opt.value = "";
      opt.textContent = "Default";
      this.chatModelSelect.appendChild(opt);
      this.chatModelSelect.disabled = true;
      return;
    }

    this.chatModelSelect.disabled = false;
    for (const m of harness.models) {
      const opt = document.createElement("option");
      opt.value = m.id;
      opt.textContent = m.display_name;
      this.chatModelSelect.appendChild(opt);
    }

    const savedModel = readStorage(CHAT_MODEL_STORAGE_PREFIX + harnessId);
    const validSaved = harness.models.some((m) => m.id === savedModel);
    this.chatModelSelect.value = validSaved
      ? savedModel!
      : harness.models[0].id;
  }

  private async restoreChatThreadForTab(tabId: string): Promise<void> {
    const tab = this.tabs.find((t) => t.id === tabId);
    if (!tab || tab.filePath === null) return;
    const harnessId = this.chatHarnessSelect.value;
    if (!harnessId) return;

    const state = this.getChatState(tab.id);
    if (state.streaming) return;
    if (
      state.harnessId === harnessId &&
      (state.sessionId !== null || state.messages.length > 0)
    ) {
      return;
    }

    try {
      const thread = await loadChatThread(tab.filePath, harnessId);
      if (!this.tabs.some((t) => t.id === tabId)) return;
      if (state.streaming || this.chatHarnessSelect.value !== harnessId) return;

      state.harnessId = harnessId;
      if (thread) {
        state.sessionId = thread.session_id;
        state.messages =
          thread.messages.length > 0
            ? thread.messages
            : [{ role: "note", text: "Continuing your previous chat." }];
      } else {
        state.sessionId = null;
        state.messages = [];
      }

      if (tabId === this.activeTabId) {
        this.updateChatUI();
      }
    } catch (err) {
      this.log("warn", `Failed to load prior chat thread: ${String(err)}`);
    }
  }

  private getChatState(tabId: string): {
    sessionId: string | null;
    harnessId: string | null;
    messages: ChatMessage[];
    streaming: boolean;
  } {
    let state = this.chatStateByTab.get(tabId);
    if (!state) {
      state = {
        sessionId: null,
        harnessId: null,
        messages: [],
        streaming: false,
      };
      this.chatStateByTab.set(tabId, state);
    }
    return state;
  }

  private updateChatUI(): void {
    const tab = this.activeTab();
    const unsaved = tab.filePath === null;
    const state = this.getChatState(tab.id);
    const selectedHarness = this.chatHarnesses.find(
      (h) => h.id === this.chatHarnessSelect.value
    );
    const noHarnessAvailable =
      this.chatHarnesses.length > 0 &&
      (!selectedHarness || !selectedHarness.available);

    this.chatNotice.classList.toggle("hidden", !unsaved);
    this.chatInput.disabled = unsaved || state.streaming || noHarnessAvailable;
    this.chatSendBtn.disabled = unsaved || state.streaming || noHarnessAvailable;

    this.chatMessagesEl.innerHTML = "";
    if (state.messages.length === 0) {
      const empty = document.createElement("div");
      empty.className = "chat-empty";
      empty.textContent = unsaved
        ? "Save the active document to start chatting."
        : noHarnessAvailable
        ? "No chat harness is installed."
        : "Ask AI to inspect or edit this model.";
      this.chatMessagesEl.appendChild(empty);
      return;
    }

    for (const msg of state.messages) {
      const el = document.createElement("div");
      el.className = `chat-msg ${msg.role}`;
      if (msg.role === "assistant") {
        el.appendChild(renderMarkdown(msg.text));
      } else {
        el.textContent = msg.text;
      }
      this.chatMessagesEl.appendChild(el);
    }
    this.chatMessagesEl.scrollTop = this.chatMessagesEl.scrollHeight;
  }

  private async handleChatSend(): Promise<void> {
    const tab = this.activeTab();
    if (tab.filePath === null) return;
    const state = this.getChatState(tab.id);
    if (state.streaming) return;

    const harnessId = this.chatHarnessSelect.value;
    const harness = this.chatHarnesses.find((h) => h.id === harnessId);
    if (!harness || !harness.available) return;

    const prompt = this.chatInput.value.trim();
    if (!prompt) return;

    if (state.harnessId !== harnessId) {
      state.sessionId = null;
      state.harnessId = harnessId;
    }

    const model = this.chatModelSelect.value;

    this.chatInput.value = "";
    state.messages.push({ role: "user", text: prompt });
    state.streaming = true;
    this.updateChatUI();

    try {
      await sendChatMessage({
        prompt,
        filePath: tab.filePath,
        harnessId,
        model,
        sessionId: state.sessionId,
      });
    } catch (err) {
      state.streaming = false;
      state.messages.push({ role: "error", text: String(err) });
      this.updateChatUI();
    }
  }

  private appendAssistantText(
    messages: ChatMessage[],
    text: string
  ): void {
    if (!text) return;
    const last = messages[messages.length - 1];
    if (last && last.role === "assistant") {
      last.text += text;
    } else {
      messages.push({ role: "assistant", text });
    }
  }

  private handleChatEvent(payload: unknown): void {
    const event = normalizeChatEvent(payload);
    if (!event) return;

    let targetTabId: string | undefined;
    for (const [id, st] of this.chatStateByTab.entries()) {
      if (st.streaming) {
        targetTabId = id;
        break;
      }
    }
    if (!targetTabId) {
      targetTabId = this.activeTabId;
    }
    const state = this.getChatState(targetTabId);

    switch (event.type) {
      case "session":
        if (event.session_id) {
          state.sessionId = event.session_id;
        }
        break;
      case "text":
        this.appendAssistantText(state.messages, event.text);
        break;
      case "tool":
        state.messages.push({
          role: "tool",
          text: `Tool: ${event.name}`,
        });
        break;
      case "error":
        state.streaming = false;
        state.messages.push({ role: "error", text: event.message });
        break;
      case "finished":
        state.streaming = false;
        break;
    }

    if (targetTabId === this.activeTabId) {
      this.updateChatUI();
    }
  }
}

window.addEventListener("DOMContentLoaded", () => {
  const app = new OcadApp();
  void app.init();
});
