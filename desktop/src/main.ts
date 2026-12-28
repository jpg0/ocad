import "./styles.css";
import {
  ChatStore,
  type ChatEffect,
  type SlicerOverrides,
  type SlicerRefreshRequest,
} from "./chatStore";
import {
  DEFAULT_OCAD_SOURCE,
  DocumentController,
  isEditableCadFile,
  languageForPath,
  pickInitialFile,
} from "./documentController";
import { CodeEditor } from "./editor";
import { ApiError, HttpApiClient, type ApiClient } from "./ipc";
import { renderMarkdown } from "./markdown";
import { describeToolCall, renderToolMessage } from "./toolDisplay";
import { escapeHtml, ModalHost } from "./modals";
import { SlicerController } from "./slicerController";
import type {
  ChatInfo,
  DecodedRender,
  DocumentLanguage,
  HealthInfo,
  ManyfoldModel,
  ProjectSummary,
  ServerEvent,
  StudioMode,
  SyncStatus,
  ViewPreset,
} from "./types";
import { CadViewport } from "./viewport";

declare const __BUILD_HASH__: string;
declare const __BUILD_TIME__: string;

function formatBuildTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return iso;
  }
  const pad = (value: number): string => String(value).padStart(2, "0");
  const datePart = `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
  const timePart = `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`;
  const tzPart = new Intl.DateTimeFormat(undefined, { timeZoneName: "short" })
    .formatToParts(date)
    .find((part) => part.type === "timeZoneName")?.value;
  return tzPart ? `${datePart} ${timePart} ${tzPart}` : `${datePart} ${timePart}`;
}

const BUILD_HASH_SHORT = __BUILD_HASH__.slice(0, 7);
const BUILD_TIME_SHORT = formatBuildTime(__BUILD_TIME__);
const BUILD_LABEL = `${BUILD_HASH_SHORT} · ${BUILD_TIME_SHORT}`;
const BUILD_TITLE = `Build ${__BUILD_HASH__} (${BUILD_TIME_SHORT})`;

const STORAGE_PROJECT_KEY = "ocad.web.project";
const STORAGE_FILE_KEY = "ocad.web.file";
const STORAGE_CHAT_MODEL_KEY = "ocad.web.chat.model";
const STORAGE_SIDEBAR_OPEN_KEY = "ocad.web.sidebar.open";
const STORAGE_CHAT_OPEN_KEY = "ocad.web.chat.open";
const STORAGE_LEFT_TAB_KEY = "ocad.web.left.tab";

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

class OcadWebApp {
  private api: ApiClient;
  private chat = new ChatStore();
  private slicer = new SlicerController();
  private docs: DocumentController;
  private modals!: ModalHost;

  private health: HealthInfo = {
    ok: true,
    manyfold_configured: false,
    pancake_configured: false,
    bambuddy_configured: false,
    bambuddy_url: null,
    auth_required: false,
  };
  private projects: ProjectSummary[] = [];
  private mode: StudioMode = "design";
  private sidebarOpen = true;
  private chatOpen = true;
  private leftTab: "chat" | "code" = "chat";
  private consoleOpen = false;
  private axesVisible = true;
  private compassVisible = true;
  private sseConnected = true;
  private currentPrintUrl = "";
  private unsubscribeEvents: (() => void) | null = null;
  private chatInfo: ChatInfo = { available: false, models: [] };

  private editor!: CodeEditor;
  private viewport!: CadViewport;

  private sidebarBtn!: HTMLButtonElement;
  private modeDesignBtn!: HTMLButtonElement;
  private modeSliceBtn!: HTMLButtonElement;
  private modePrintBtn!: HTMLButtonElement;
  private headerTitle!: HTMLElement;
  private newFileBtn!: HTMLButtonElement;
  private uploadStepBtn!: HTMLButtonElement;
  private saveBtn!: HTMLButtonElement;
  private exportBtn!: HTMLButtonElement;
  private exportMenu!: HTMLElement;
  private exportStlBtn!: HTMLButtonElement;
  private exportStepBtn!: HTMLButtonElement;
  private convertBtn!: HTMLButtonElement;
  private tessSelect!: HTMLSelectElement;
  private slicerBtn!: HTMLButtonElement;
  private slicerStaleDot!: HTMLElement;
  private syncBadge!: HTMLElement;
  private manyfoldBtn!: HTMLButtonElement;
  private consoleBtn!: HTMLButtonElement;
  private chatToggleBtn!: HTMLButtonElement;

  private sidebar!: HTMLElement;
  private projectListEl!: HTMLElement;
  private fileListEl!: HTMLElement;
  private sidebarNewProjectBtn!: HTMLButtonElement;
  private sidebarManyfoldBtn!: HTMLButtonElement;
  private sidebarNewFileBtn!: HTMLButtonElement;
  private sidebarUploadBtn!: HTMLButtonElement;
  private uploadInput!: HTMLInputElement;

  private designPane!: HTMLElement;
  private editorPane!: HTMLElement;
  private editorHost!: HTMLElement;
  private langBadge!: HTMLElement;
  private viewportPane!: HTMLElement;
  private measurementsBadge!: HTMLElement;
  private orthoBtn!: HTMLButtonElement;
  private axesBtn!: HTMLButtonElement;
  private compassBtn!: HTMLButtonElement;

  private slicePane!: HTMLElement;
  private sliceStrip!: HTMLElement;
  private sliceStripText!: HTMLElement;
  private sliceResyncBtn!: HTMLButtonElement;
  private sliceReloadBtn!: HTMLButtonElement;
  private sliceOpenTabLink!: HTMLAnchorElement;
  private slicerFrame!: HTMLIFrameElement;

  private printPane!: HTMLElement;
  private printStripText!: HTMLElement;
  private printReloadBtn!: HTMLButtonElement;
  private printOpenTabLink!: HTMLAnchorElement;
  private printEmpty!: HTMLElement;
  private printFrame!: HTMLIFrameElement;

  private chatSplitter!: HTMLElement;
  private chatDock!: HTMLElement;
  private leftTabChatBtn!: HTMLButtonElement;
  private leftTabCodeBtn!: HTMLButtonElement;
  private chatPane!: HTMLElement;
  private chatModelSelect!: HTMLSelectElement;
  private chatNewBtn!: HTMLButtonElement;
  private chatStopBtn!: HTMLButtonElement;
  private chatNotice!: HTMLElement;
  private chatMessagesEl!: HTMLElement;
  private chatInput!: HTMLTextAreaElement;
  private chatSendBtn!: HTMLButtonElement;

  private consolePane!: HTMLElement;
  private consoleBody!: HTMLElement;
  private statusBar!: HTMLElement;

  constructor(api: ApiClient = new HttpApiClient()) {
    this.api = api;
    this.docs = new DocumentController(this.api, {
      onDocumentOpened: ({
        filePath,
        contents,
        language,
        badgeLabel,
        editable,
        cachedRender,
      }) => {
        this.editor.setDocument(contents, language);
        this.langBadge.textContent = badgeLabel;
        this.langBadge.classList.remove("hidden");
        this.persistSelection();
        this.renderSidebar();
        this.updateHeaderState();
        this.updateSlicerStaleUI();

        if (cachedRender && editable) {
          this.viewport.setMesh(cachedRender.positions, cachedRender.indices);
          this.updateMeasurements();
          this.updateStatusSuccess(cachedRender);
        } else if (editable) {
          this.measurementsBadge.classList.add("hidden");
        } else {
          this.measurementsBadge.classList.add("hidden");
          this.statusBar.className = "statusbar";
          this.statusBar.textContent = `Viewing ${filePath}`;
        }
      },
      onDocumentCleared: ({ projectCleared }) => {
        this.editor.setDocument("", "ocad");
        this.viewport.clearMesh();
        this.measurementsBadge.classList.add("hidden");
        this.measurementsBadge.textContent = "";
        if (projectCleared) {
          this.persistSelection();
          this.updateChatUI();
        }
        this.updateHeaderState();
        this.updateSlicerStaleUI();
      },
      onDirtyChanged: () => {
        this.updateHeaderState();
        this.updateSlicerStaleUI();
      },
      onRenderStarted: () => {
        this.statusBar.className = "statusbar";
        this.statusBar.textContent =
          "rendering… the viewport still shows the previous mesh";
      },
      onRenderSuccess: (decoded, diagnostics) => {
        this.viewport.setMesh(decoded.positions, decoded.indices);
        this.updateMeasurements();
        this.editor.setDiagnostics(diagnostics);
        this.updateStatusSuccess(decoded);
      },
      onRenderError: (message) => {
        this.updateStatusError(message);
      },
      onSyncStatusUpdated: (projectId, status) => {
        const project = this.projects.find((p) => p.id === projectId);
        if (project) {
          project.sync_status = status;
          this.updateSyncBadge();
        }
      },
      onLog: (level, text) => {
        this.log(level, text);
      },
      onFileReloaded: (_filePath, contents, language) => {
        this.editor.setDocument(contents, language);
        this.updateHeaderState();
        this.updateSlicerStaleUI();
      },
    });
  }

  async init(): Promise<void> {
    this.sidebarOpen = readStorage(STORAGE_SIDEBAR_OPEN_KEY) !== "0";
    this.chatOpen = readStorage(STORAGE_CHAT_OPEN_KEY) !== "0";
    this.leftTab = readStorage(STORAGE_LEFT_TAB_KEY) === "code" ? "code" : "chat";

    this.buildDOM();

    this.editor = new CodeEditor(
      this.editorHost,
      this.docs.source,
      "ocad",
      (nextSource) => this.docs.onSourceChanged(nextSource)
    );
    this.viewport = new CadViewport(this.viewportPane);

    this.setupChatSplitter();
    this.setupKeyboardShortcuts();
    this.setupGlobalDismiss();
    this.applySidebarVisibility();
    this.applyChatVisibility();
    this.applyLeftTabVisibility();
    this.applyModeVisibility();

    this.api.setUnauthorizedHandler(() => {
      if (!this.modals.isAuthModalOpen) {
        this.showAuthModal();
      }
    });

    await this.bootstrapSession();
  }

  private buildDOM(): void {
    const root = document.getElementById("app")!;
    root.innerHTML = `
      <div class="shell">
        <header class="header">
          <div class="header-group">
            <button id="btn-sidebar" title="Toggle Projects & Files (Cmd/Ctrl+O)">Projects</button>
            <div class="segmented-control">
              <button id="btn-mode-design" class="active">Design</button>
              <button id="btn-mode-slice">Slice</button>
              <button id="btn-mode-print">Print</button>
            </div>
          </div>
          <div class="header-sep"></div>
          <div class="header-title" id="header-title">No project selected</div>
          <div class="header-spacer"></div>
          <div class="header-group">
            <button id="btn-new-file" title="New file in active project">New File</button>
            <button id="btn-upload-step" title="Upload STEP / CAD file">Upload STEP</button>
            <button id="btn-save" title="Save & sync (Cmd/Ctrl+S)">Save</button>
            <div class="dropdown">
              <button id="btn-export">Export ▾</button>
              <div class="dropdown-menu hidden" id="export-menu">
                <button id="btn-export-stl">Export STL</button>
                <button id="btn-export-step">Export STEP</button>
              </div>
            </div>
            <button id="btn-convert" class="hidden" title="Convert OpenSCAD to OCAD">Convert to OCAD</button>
          </div>
          <div class="header-sep"></div>
          <div class="header-group">
            <select id="select-tess" title="Tessellation angle">
              <option value="30">30°</option>
              <option value="15" selected>15°</option>
              <option value="5">5°</option>
              <option value="2">2°</option>
            </select>
            <button id="btn-slicer" class="slicer-btn" title="Export and send active file to PancakeSlicer">
              <span class="stale-dot hidden" id="slicer-stale-dot"></span>
              <span>Send to Slicer</span>
            </button>
          </div>
          <div class="header-sep"></div>
          <div class="header-group">
            <span class="sync-badge hidden" id="sync-badge">
              <span class="sync-badge-dot"></span>
              <span id="sync-badge-text">idle</span>
            </span>
            <button id="btn-manyfold" class="hidden" title="Manyfold library & sync">Manyfold</button>
            <button id="btn-console">Console</button>
            <button id="btn-chat-toggle" title="Toggle AI Chat (Cmd/Ctrl+L)">Chat</button>
          </div>
        </header>

        <div class="body-row">
          <aside class="sidebar" id="sidebar">
            <div class="sidebar-section projects">
              <div class="sidebar-section-header">
                <span>Projects</span>
                <div class="sidebar-actions">
                  <button id="btn-sidebar-new-project" title="Create new project">+ New</button>
                </div>
              </div>
              <div class="sidebar-list" id="project-list"></div>
              <div class="sidebar-footer hidden" id="sidebar-manyfold-footer">
                <button id="btn-sidebar-manyfold">Open from Manyfold</button>
              </div>
            </div>
            <div class="sidebar-section files">
              <div class="sidebar-section-header">
                <span>Files</span>
                <div class="sidebar-actions">
                  <button id="btn-sidebar-new-file" title="New file">+ File</button>
                  <button id="btn-sidebar-upload" title="Upload file">Upload</button>
                </div>
              </div>
              <div class="sidebar-list" id="file-list"></div>
            </div>
          </aside>

          <div class="main-area">
            <div class="workspace-row">
              <aside class="chat-dock" id="chat-dock">
                <div class="dock-tabs">
                  <button class="dock-tab active" id="btn-left-tab-chat">Chat</button>
                  <button class="dock-tab" id="btn-left-tab-code">Code</button>
                </div>
                <div class="chat-pane" id="chat-pane">
                  <div class="chat-header">
                    <select id="select-chat-model" title="Claude model"></select>
                    <button id="btn-chat-new" title="Reset conversation for this project">New Chat</button>
                    <button id="btn-chat-stop" class="danger hidden">Stop</button>
                  </div>
                  <div class="chat-notice hidden" id="chat-notice"></div>
                  <div class="chat-messages" id="chat-messages"></div>
                  <div class="chat-input-row">
                    <textarea
                      class="chat-input"
                      id="chat-input"
                      rows="2"
                      placeholder="Ask Claude to inspect or edit this project... (Enter to send)"
                    ></textarea>
                    <button id="btn-chat-send" class="primary">Send</button>
                  </div>
                </div>
                <div class="editor-pane hidden" id="editor-pane">
                  <div class="lang-badge" id="lang-badge">.ocad</div>
                  <div class="editor-host" id="editor-host"></div>
                </div>
              </aside>

              <div class="splitter" id="chat-splitter"></div>

              <div class="stage">
                <div class="design-pane" id="design-pane">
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

                <div class="slice-pane hidden" id="slice-pane">
                  <div class="slice-strip" id="slice-strip">
                    <span class="slice-strip-text" id="slice-strip-text">PancakeSlicer workspace</span>
                    <button id="btn-slice-resync" class="hidden primary">Re-sync to Slicer</button>
                    <button id="btn-slice-reload">Reload</button>
                    <a id="link-slice-open" href="/slicer/" target="_blank" rel="noopener">Open in tab</a>
                  </div>
                  <iframe class="slicer-frame" id="slicer-frame" src="/slicer/"></iframe>
                </div>

                <div class="print-pane hidden" id="print-pane">
                  <div class="slice-strip" id="print-strip">
                    <span class="slice-strip-text" id="print-strip-text">Bambuddy</span>
                    <button id="btn-print-reload" disabled>Reload</button>
                    <a id="link-print-open" class="hidden" href="#" target="_blank" rel="noopener">Open in tab</a>
                  </div>
                  <div class="print-empty hidden" id="print-empty">
                    <p>Bambuddy is not configured.</p>
                    <p>Set <code>BAMBUDDY_URL</code> on <code>ocad-web</code> to your Bambuddy URL (for example, <code>https://bambuddy.example.com</code> or <code>http://192.168.1.20:8000</code>).</p>
                    <p>To allow embedding in this tab, set <code>TRUSTED_FRAME_ORIGINS</code> on Bambuddy to this app's origin.</p>
                  </div>
                  <iframe class="slicer-frame hidden" id="print-frame"></iframe>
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
          </div>
        </div>

        <footer class="bottom-bar">
          <span class="build-info" id="build-info" title="${escapeHtml(BUILD_TITLE)}">${escapeHtml(BUILD_LABEL)}</span>
          <div class="statusbar" id="statusbar">Ready</div>
        </footer>

        <input type="file" id="upload-input" class="hidden" accept=".step,.stp,.stl,.obj,.ocad,.ml,.scad" />
        <div id="modal-root"></div>
      </div>
    `;

    this.sidebarBtn = document.getElementById("btn-sidebar") as HTMLButtonElement;
    this.modeDesignBtn = document.getElementById("btn-mode-design") as HTMLButtonElement;
    this.modeSliceBtn = document.getElementById("btn-mode-slice") as HTMLButtonElement;
    this.modePrintBtn = document.getElementById("btn-mode-print") as HTMLButtonElement;
    this.headerTitle = document.getElementById("header-title")!;
    this.newFileBtn = document.getElementById("btn-new-file") as HTMLButtonElement;
    this.uploadStepBtn = document.getElementById("btn-upload-step") as HTMLButtonElement;
    this.saveBtn = document.getElementById("btn-save") as HTMLButtonElement;
    this.exportBtn = document.getElementById("btn-export") as HTMLButtonElement;
    this.exportMenu = document.getElementById("export-menu")!;
    this.exportStlBtn = document.getElementById("btn-export-stl") as HTMLButtonElement;
    this.exportStepBtn = document.getElementById("btn-export-step") as HTMLButtonElement;
    this.convertBtn = document.getElementById("btn-convert") as HTMLButtonElement;
    this.tessSelect = document.getElementById("select-tess") as HTMLSelectElement;
    this.slicerBtn = document.getElementById("btn-slicer") as HTMLButtonElement;
    this.slicerStaleDot = document.getElementById("slicer-stale-dot")!;
    this.syncBadge = document.getElementById("sync-badge")!;
    this.manyfoldBtn = document.getElementById("btn-manyfold") as HTMLButtonElement;
    this.consoleBtn = document.getElementById("btn-console") as HTMLButtonElement;
    this.chatToggleBtn = document.getElementById("btn-chat-toggle") as HTMLButtonElement;

    this.sidebar = document.getElementById("sidebar")!;
    this.projectListEl = document.getElementById("project-list")!;
    this.fileListEl = document.getElementById("file-list")!;
    this.sidebarNewProjectBtn = document.getElementById("btn-sidebar-new-project") as HTMLButtonElement;
    this.sidebarManyfoldBtn = document.getElementById("btn-sidebar-manyfold") as HTMLButtonElement;
    this.sidebarNewFileBtn = document.getElementById("btn-sidebar-new-file") as HTMLButtonElement;
    this.sidebarUploadBtn = document.getElementById("btn-sidebar-upload") as HTMLButtonElement;
    this.uploadInput = document.getElementById("upload-input") as HTMLInputElement;

    this.designPane = document.getElementById("design-pane")!;
    this.editorPane = document.getElementById("editor-pane")!;
    this.editorHost = document.getElementById("editor-host")!;
    this.langBadge = document.getElementById("lang-badge")!;
    this.viewportPane = document.getElementById("viewport-pane")!;
    this.measurementsBadge = document.getElementById("viewport-measurements")!;
    this.orthoBtn = document.getElementById("btn-ortho") as HTMLButtonElement;
    this.axesBtn = document.getElementById("btn-axes") as HTMLButtonElement;
    this.compassBtn = document.getElementById("btn-compass") as HTMLButtonElement;

    this.slicePane = document.getElementById("slice-pane")!;
    this.sliceStrip = document.getElementById("slice-strip")!;
    this.sliceStripText = document.getElementById("slice-strip-text")!;
    this.sliceResyncBtn = document.getElementById("btn-slice-resync") as HTMLButtonElement;
    this.sliceReloadBtn = document.getElementById("btn-slice-reload") as HTMLButtonElement;
    this.sliceOpenTabLink = document.getElementById("link-slice-open") as HTMLAnchorElement;
    this.slicerFrame = document.getElementById("slicer-frame") as HTMLIFrameElement;

    this.printPane = document.getElementById("print-pane")!;
    this.printStripText = document.getElementById("print-strip-text")!;
    this.printReloadBtn = document.getElementById("btn-print-reload") as HTMLButtonElement;
    this.printOpenTabLink = document.getElementById("link-print-open") as HTMLAnchorElement;
    this.printEmpty = document.getElementById("print-empty")!;
    this.printFrame = document.getElementById("print-frame") as HTMLIFrameElement;

    this.chatSplitter = document.getElementById("chat-splitter")!;
    this.chatDock = document.getElementById("chat-dock")!;
    this.leftTabChatBtn = document.getElementById("btn-left-tab-chat") as HTMLButtonElement;
    this.leftTabCodeBtn = document.getElementById("btn-left-tab-code") as HTMLButtonElement;
    this.chatPane = document.getElementById("chat-pane")!;
    this.chatModelSelect = document.getElementById("select-chat-model") as HTMLSelectElement;
    this.chatNewBtn = document.getElementById("btn-chat-new") as HTMLButtonElement;
    this.chatStopBtn = document.getElementById("btn-chat-stop") as HTMLButtonElement;
    this.chatNotice = document.getElementById("chat-notice")!;
    this.chatMessagesEl = document.getElementById("chat-messages")!;
    this.chatInput = document.getElementById("chat-input") as HTMLTextAreaElement;
    this.chatSendBtn = document.getElementById("btn-chat-send") as HTMLButtonElement;

    this.consolePane = document.getElementById("console-pane")!;
    this.consoleBody = document.getElementById("console-body")!;
    this.statusBar = document.getElementById("statusbar")!;
    this.modals = new ModalHost(document.getElementById("modal-root")!);

    this.sidebarBtn.addEventListener("click", () => this.toggleSidebar());
    this.modeDesignBtn.addEventListener("click", () => this.setMode("design"));
    this.modeSliceBtn.addEventListener("click", () => this.setMode("slice"));
    this.modePrintBtn.addEventListener("click", () => this.setMode("print"));
    this.newFileBtn.addEventListener("click", () => this.showNewFileModal());
    this.uploadStepBtn.addEventListener("click", () => this.triggerFileUpload());
    this.saveBtn.addEventListener("click", () => void this.docs.flushAutoSave(true));

    this.exportBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      this.exportMenu.classList.toggle("hidden");
    });
    this.exportStlBtn.addEventListener("click", () => {
      this.exportMenu.classList.add("hidden");
      void this.handleExport("stl");
    });
    this.exportStepBtn.addEventListener("click", () => {
      this.exportMenu.classList.add("hidden");
      void this.handleExport("step");
    });
    this.convertBtn.addEventListener("click", () => void this.handleConvertToOcad());

    this.tessSelect.addEventListener("change", () => {
      this.docs.setTessellationDeg(Number(this.tessSelect.value));
    });
    this.slicerBtn.addEventListener("click", () => void this.handleSendToSlicer());
    this.manyfoldBtn.addEventListener("click", () => this.showManyfoldModal());
    this.consoleBtn.addEventListener("click", () => this.toggleConsole());
    this.chatToggleBtn.addEventListener("click", () => this.toggleChat());
    this.leftTabChatBtn.addEventListener("click", () => this.setLeftTab("chat"));
    this.leftTabCodeBtn.addEventListener("click", () => this.setLeftTab("code"));

    this.sidebarNewProjectBtn.addEventListener("click", () => this.showNewProjectModal());
    this.sidebarManyfoldBtn.addEventListener("click", () => this.showManyfoldModal());
    this.sidebarNewFileBtn.addEventListener("click", () => this.showNewFileModal());
    this.sidebarUploadBtn.addEventListener("click", () => this.triggerFileUpload());
    this.uploadInput.addEventListener("change", () => void this.handleUploadInputChange());

    document.querySelectorAll("[data-preset]").forEach((el) => {
      el.addEventListener("click", () => {
        const preset = (el as HTMLElement).dataset.preset as ViewPreset;
        this.viewport.applyPreset(preset);
      });
    });
    document.getElementById("btn-fit")!.addEventListener("click", () => {
      this.viewport.fitToMesh();
    });
    this.orthoBtn.addEventListener("click", () => {
      const ortho = this.viewport.toggleProjection();
      this.orthoBtn.classList.toggle("active", ortho);
    });
    this.axesBtn.addEventListener("click", () => {
      this.axesVisible = !this.axesVisible;
      this.viewport.setAxesVisible(this.axesVisible);
      this.axesBtn.classList.toggle("active", this.axesVisible);
    });
    this.compassBtn.addEventListener("click", () => {
      this.compassVisible = !this.compassVisible;
      this.viewport.setCompassVisible(this.compassVisible);
      this.compassBtn.classList.toggle("active", this.compassVisible);
    });

    this.sliceResyncBtn.addEventListener("click", () => void this.handleSendToSlicer());
    this.sliceReloadBtn.addEventListener("click", () => this.reloadSlicerFrame());
    this.printReloadBtn.addEventListener("click", () => this.reloadPrintFrame());

    this.chatModelSelect.addEventListener("change", () => {
      writeStorage(STORAGE_CHAT_MODEL_KEY, this.chatModelSelect.value);
    });
    this.chatNewBtn.addEventListener("click", () => void this.handleChatReset());
    this.chatStopBtn.addEventListener("click", () => void this.handleChatStop());
    this.chatSendBtn.addEventListener("click", () => void this.handleChatSend());
    this.chatInput.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && !e.shiftKey && !e.altKey && !e.metaKey && !e.ctrlKey) {
        e.preventDefault();
        void this.handleChatSend();
      }
    });

    document.getElementById("btn-console-clear")!.addEventListener("click", () => {
      this.consoleBody.innerHTML = "";
    });
  }

  private setupGlobalDismiss(): void {
    window.addEventListener("click", () => {
      this.exportMenu.classList.add("hidden");
    });
  }

  private setupChatSplitter(): void {
    let dragging = false;

    this.chatSplitter.addEventListener("mousedown", (e) => {
      e.preventDefault();
      dragging = true;
      document.body.style.cursor = "col-resize";
    });

    window.addEventListener("mousemove", (e) => {
      if (!dragging) return;
      const rowRect = this.chatDock.parentElement!.getBoundingClientRect();
      const nextWidth = e.clientX - rowRect.left;
      const maxWidth = Math.max(260, Math.min(720, rowRect.width - 240));
      const clamped = Math.max(260, Math.min(maxWidth, nextWidth));
      this.chatDock.style.width = `${clamped}px`;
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
      if (key === "s") {
        e.preventDefault();
        void this.docs.flushAutoSave(true);
      } else if (key === "o") {
        e.preventDefault();
        this.toggleSidebar();
      } else if (key === "a" && e.shiftKey) {
        e.preventDefault();
        this.viewport.fitToMesh();
      } else if (key === "l") {
        e.preventDefault();
        this.toggleChat();
      }
    });
  }

  private async bootstrapSession(): Promise<void> {
    try {
      this.health = await this.api.getHealth();
    } catch (err) {
      this.log("error", `Failed to reach backend: ${String(err)}`);
    }

    this.updateManyfoldVisibility();
    this.updatePrintStripState();

    try {
      this.projects = await this.api.listProjects();
    } catch (err) {
      if (err instanceof ApiError && err.status === 401) {
        this.showAuthModal();
        return;
      }
      this.log("error", `Failed to load projects: ${String(err)}`);
      this.projects = [];
    }

    this.startEventStream();
    void this.loadChatInfo();
    this.renderSidebar();

    const params = new URLSearchParams(window.location.search);
    const urlManyfold = params.get("manyfold");
    const urlProject = params.get("project");
    const urlFile = params.get("file");
    const storedProject = readStorage(STORAGE_PROJECT_KEY);
    const storedFile = readStorage(STORAGE_FILE_KEY);

    let manyfoldProject: ProjectSummary | null = null;
    if (urlManyfold && urlManyfold.length > 0) {
      manyfoldProject =
        this.projects.find((p) => p.manyfold_id === urlManyfold) ?? null;
      if (!manyfoldProject && this.health.manyfold_configured) {
        try {
          const opened = await this.api.openManyfoldModel(urlManyfold);
          await this.refreshProjects();
          manyfoldProject =
            this.projects.find((p) => p.id === opened.id) ?? opened;
        } catch (err) {
          this.log(
            "error",
            `Failed to open Manyfold model ${urlManyfold}: ${String(err)}`
          );
        }
      }
    }

    const targetProject =
      manyfoldProject ??
      this.projects.find((p) => p.id === urlProject) ??
      this.projects.find((p) => p.id === storedProject) ??
      this.projects[0] ??
      null;

    if (targetProject) {
      const desiredFile =
        manyfoldProject && targetProject.id === manyfoldProject.id
          ? urlFile
          : targetProject.id === urlProject
          ? urlFile
          : targetProject.id === storedProject
          ? storedFile
          : null;
      const targetFile =
        desiredFile && targetProject.files.includes(desiredFile)
          ? desiredFile
          : pickInitialFile(targetProject.files);
      await this.selectProject(targetProject.id, targetFile);
    } else {
      this.updateHeaderState();
      this.updateChatUI();
    }
  }

  private updateManyfoldVisibility(): void {
    const show = this.health.manyfold_configured;
    this.manyfoldBtn.classList.toggle("hidden", !show);
    this.syncBadge.classList.toggle("hidden", !show);
    document
      .getElementById("sidebar-manyfold-footer")!
      .classList.toggle("hidden", !show);
  }

  private startEventStream(): void {
    if (this.unsubscribeEvents) {
      this.unsubscribeEvents();
    }
    this.unsubscribeEvents = this.api.subscribeEvents(
      (event) => this.handleServerEvent(event),
      (connected) => {
        this.sseConnected = connected;
        this.updateSyncBadge();
      }
    );
  }

  private async loadChatInfo(): Promise<void> {
    try {
      this.chatInfo = await this.api.getChatInfo();
    } catch (err) {
      this.log("warn", `Failed to load chat info: ${String(err)}`);
      this.chatInfo = { available: false, models: [] };
    }

    this.chatModelSelect.innerHTML = "";
    if (this.chatInfo.models.length === 0) {
      const opt = document.createElement("option");
      opt.value = "";
      opt.textContent = "Default";
      this.chatModelSelect.appendChild(opt);
      this.chatModelSelect.disabled = true;
    } else {
      this.chatModelSelect.disabled = false;
      for (const m of this.chatInfo.models) {
        const opt = document.createElement("option");
        opt.value = m.id;
        opt.textContent = m.display_name;
        this.chatModelSelect.appendChild(opt);
      }
      const savedModel = readStorage(STORAGE_CHAT_MODEL_KEY);
      const valid = this.chatInfo.models.some((m) => m.id === savedModel);
      this.chatModelSelect.value = valid
        ? savedModel!
        : this.chatInfo.models[0].id;
    }

    this.updateChatUI();
  }

  private activeProject(): ProjectSummary | null {
    if (!this.docs.activeProjectId) return null;
    return this.projects.find((p) => p.id === this.docs.activeProjectId) ?? null;
  }

  private persistSelection(): void {
    const url = new URL(window.location.href);
    if (this.docs.activeProjectId) {
      writeStorage(STORAGE_PROJECT_KEY, this.docs.activeProjectId);
      url.searchParams.set("project", this.docs.activeProjectId);
    } else {
      url.searchParams.delete("project");
    }
    if (this.docs.activeFilePath) {
      writeStorage(STORAGE_FILE_KEY, this.docs.activeFilePath);
      url.searchParams.set("file", this.docs.activeFilePath);
    } else {
      url.searchParams.delete("file");
    }
    window.history.replaceState(null, "", url.toString());
  }

  private toggleSidebar(): void {
    this.sidebarOpen = !this.sidebarOpen;
    writeStorage(STORAGE_SIDEBAR_OPEN_KEY, this.sidebarOpen ? "1" : "0");
    this.applySidebarVisibility();
  }

  private applySidebarVisibility(): void {
    this.sidebar.classList.toggle("hidden", !this.sidebarOpen);
    this.sidebarBtn.classList.toggle("active", this.sidebarOpen);
  }

  private toggleChat(): void {
    this.chatOpen = !this.chatOpen;
    writeStorage(STORAGE_CHAT_OPEN_KEY, this.chatOpen ? "1" : "0");
    this.applyChatVisibility();
    if (this.chatOpen && this.leftTab === "chat" && !this.chatInput.disabled) {
      this.chatInput.focus();
    }
  }

  private setLeftTab(tab: "chat" | "code"): void {
    this.leftTab = tab;
    writeStorage(STORAGE_LEFT_TAB_KEY, tab);
    if (!this.chatOpen) {
      this.chatOpen = true;
      writeStorage(STORAGE_CHAT_OPEN_KEY, "1");
      this.applyChatVisibility();
    }
    this.applyLeftTabVisibility();
    if (tab === "chat" && !this.chatInput.disabled) {
      this.chatInput.focus();
    }
  }

  private applyLeftTabVisibility(): void {
    const isCode = this.leftTab === "code";
    this.chatPane.classList.toggle("hidden", isCode);
    this.editorPane.classList.toggle("hidden", !isCode);
    this.leftTabChatBtn.classList.toggle("active", !isCode);
    this.leftTabCodeBtn.classList.toggle("active", isCode);
  }

  private applyChatVisibility(): void {
    this.chatDock.classList.toggle("hidden", !this.chatOpen);
    this.chatSplitter.classList.toggle("hidden", !this.chatOpen);
    this.chatToggleBtn.classList.toggle("active", this.chatOpen);
  }

  private toggleConsole(): void {
    this.consoleOpen = !this.consoleOpen;
    this.consolePane.classList.toggle("hidden", !this.consoleOpen);
    this.consoleBtn.classList.toggle("active", this.consoleOpen);
  }

  private setMode(nextMode: StudioMode): void {
    this.mode = nextMode;
    this.applyModeVisibility();
    if (nextMode === "slice") {
      this.syncSlicerFrameForActiveProject();
      this.maybeAutoSendToSlicer();
    } else if (nextMode === "print") {
      this.syncPrintFrame();
    }
  }

  private applyModeVisibility(): void {
    const isDesign = this.mode === "design";
    const isSlice = this.mode === "slice";
    const isPrint = this.mode === "print";
    this.designPane.classList.toggle("hidden", !isDesign);
    this.slicePane.classList.toggle("hidden", !isSlice);
    this.printPane.classList.toggle("hidden", !isPrint);
    this.modeDesignBtn.classList.toggle("active", isDesign);
    this.modeSliceBtn.classList.toggle("active", isSlice);
    this.modePrintBtn.classList.toggle("active", isPrint);
  }

  private async selectProject(
    projectId: string,
    filePath: string | null
  ): Promise<void> {
    if (
      this.docs.activeProjectId &&
      this.docs.activeProjectId !== projectId &&
      this.docs.dirty
    ) {
      await this.docs.flushAutoSave(false);
    }

    this.docs.activeProjectId = projectId;
    const project = this.activeProject();
    const nextFile =
      filePath && project?.files.includes(filePath)
        ? filePath
        : pickInitialFile(project?.files ?? []);

    this.docs.activeFilePath = null;
    this.persistSelection();
    this.renderSidebar();
    this.updateHeaderState();
    this.updateSyncBadge();
    this.updateSlicerStaleUI();
    this.syncSlicerFrameForActiveProject();

    void this.restoreChatForProject(projectId);
    this.updateChatUI();

    if (nextFile) {
      await this.docs.openFile(projectId, nextFile);
    } else {
      this.docs.clearActiveDocument();
    }
  }

  private renderSidebar(): void {
    this.projectListEl.innerHTML = "";
    if (this.projects.length === 0) {
      const empty = document.createElement("div");
      empty.className = "sidebar-empty";
      empty.textContent = "No projects yet.";
      this.projectListEl.appendChild(empty);
    } else {
      for (const proj of this.projects) {
        const row = document.createElement("div");
        row.className = `sidebar-item${proj.id === this.docs.activeProjectId ? " active" : ""}`;
        row.addEventListener("click", () => {
          if (proj.id !== this.docs.activeProjectId) {
            void this.selectProject(proj.id, null);
          }
        });

        const name = document.createElement("span");
        name.className = "sidebar-item-name";
        name.textContent = proj.name;
        name.title = proj.id;
        row.appendChild(name);

        const actions = document.createElement("div");
        actions.className = "sidebar-item-actions";

        const delBtn = document.createElement("button");
        delBtn.textContent = "×";
        delBtn.title = "Delete project";
        delBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          this.showConfirmDeleteProject(proj);
        });
        actions.appendChild(delBtn);

        row.appendChild(actions);
        this.projectListEl.appendChild(row);
      }
    }

    this.fileListEl.innerHTML = "";
    const activeProj = this.activeProject();
    if (!activeProj) {
      const empty = document.createElement("div");
      empty.className = "sidebar-empty";
      empty.textContent = "Select a project to view files.";
      this.fileListEl.appendChild(empty);
      return;
    }

    if (activeProj.files.length === 0) {
      const empty = document.createElement("div");
      empty.className = "sidebar-empty";
      empty.textContent = "No files in this project.";
      this.fileListEl.appendChild(empty);
      return;
    }

    for (const file of activeProj.files) {
      const row = document.createElement("div");
      row.className = `sidebar-item${file === this.docs.activeFilePath ? " active" : ""}`;
      row.addEventListener("click", () => {
        void this.docs.openFile(activeProj.id, file);
      });

      const name = document.createElement("span");
      name.className = "sidebar-item-name";
      name.textContent = file;
      name.title = file;
      row.appendChild(name);

      const actions = document.createElement("div");
      actions.className = "sidebar-item-actions";

      const renameBtn = document.createElement("button");
      renameBtn.textContent = "✎";
      renameBtn.title = "Rename file";
      renameBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        this.showRenameFileModal(activeProj.id, file);
      });
      actions.appendChild(renameBtn);

      const delBtn = document.createElement("button");
      delBtn.textContent = "×";
      delBtn.title = "Delete file";
      delBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        this.showConfirmDeleteFile(activeProj.id, file);
      });
      actions.appendChild(delBtn);

      row.appendChild(actions);
      this.fileListEl.appendChild(row);
    }
  }

  private updateHeaderState(): void {
    const project = this.activeProject();
    if (!project) {
      this.headerTitle.textContent = "No project selected";
      this.newFileBtn.disabled = true;
      this.uploadStepBtn.disabled = true;
      this.saveBtn.disabled = true;
      this.exportBtn.disabled = true;
      this.slicerBtn.disabled = true;
      this.convertBtn.classList.add("hidden");
      this.sidebarNewFileBtn.disabled = true;
      this.sidebarUploadBtn.disabled = true;
      return;
    }

    this.newFileBtn.disabled = false;
    this.uploadStepBtn.disabled = false;
    this.sidebarNewFileBtn.disabled = false;
    this.sidebarUploadBtn.disabled = false;

    const hasFile = Boolean(this.docs.activeFilePath);
    const editable = hasFile && isEditableCadFile(this.docs.activeFilePath!);
    const isScad =
      hasFile && languageForPath(this.docs.activeFilePath!) === "openscad";

    this.saveBtn.disabled = !hasFile;
    this.exportBtn.disabled = !editable;
    this.slicerBtn.disabled = !editable;
    this.convertBtn.classList.toggle("hidden", !isScad);

    this.headerTitle.innerHTML = "";
    const projSpan = document.createElement("span");
    projSpan.textContent = project.name;
    this.headerTitle.appendChild(projSpan);

    if (this.docs.activeFilePath) {
      const sep = document.createElement("span");
      sep.textContent = "/";
      this.headerTitle.appendChild(sep);

      const fileStrong = document.createElement("strong");
      fileStrong.textContent = this.docs.activeFilePath;
      this.headerTitle.appendChild(fileStrong);

      if (this.docs.dirty) {
        const dot = document.createElement("span");
        dot.className = "dirty-dot";
        dot.title = "Unsaved changes";
        this.headerTitle.appendChild(dot);
      }
    }
  }

  private updateSyncBadge(): void {
    if (!this.health.manyfold_configured) {
      this.syncBadge.classList.add("hidden");
      return;
    }
    this.syncBadge.classList.remove("hidden");
    const project = this.activeProject();
    let status: SyncStatus | "offline" = project?.sync_status ?? "idle";
    if (!this.sseConnected) {
      status = "offline";
    }
    this.syncBadge.className = `sync-badge ${status}`;
    const textEl = document.getElementById("sync-badge-text")!;
    textEl.textContent = status;
    this.syncBadge.title = project?.sync_error ?? `Sync status: ${status}`;
  }

  private updateSlicerStaleUI(): void {
    const editable =
      this.docs.activeFilePath !== null &&
      isEditableCadFile(this.docs.activeFilePath);
    const ui = this.slicer.getUiState(
      this.activeProject(),
      this.docs.activeFilePath,
      this.docs.source,
      editable
    );
    this.slicerStaleDot.classList.toggle("hidden", !ui.stale);
    this.sliceStrip.classList.toggle("stale", ui.stale);
    this.sliceResyncBtn.classList.toggle("hidden", !ui.stale);
    this.sliceStripText.textContent = ui.stripText;
  }

  private maybeAutoSendToSlicer(): void {
    const editable =
      this.docs.activeFilePath !== null &&
      isEditableCadFile(this.docs.activeFilePath);
    if (
      this.slicer.shouldAutoSend(
        this.activeProject(),
        this.docs.activeFilePath,
        editable,
        this.health.pancake_configured
      )
    ) {
      void this.handleSendToSlicer();
    }
  }

  private syncSlicerFrameForActiveProject(): void {
    const { url, changed } = this.slicer.syncFrameUrl(this.activeProject());
    this.sliceOpenTabLink.href = url;
    if (changed) {
      this.slicerFrame.src = url;
    }
  }

  private navigateSlicerFrame(url: string): void {
    const targetHref = new URL(url, window.location.origin).href;
    if (this.slicerFrame.src === targetHref) {
      try {
        if (this.slicerFrame.contentWindow) {
          this.slicerFrame.contentWindow.location.reload();
          return;
        }
      } catch {
      }
    }
    this.slicerFrame.src = url;
  }

  private reloadSlicerFrame(): void {
    const url = this.slicer.activeUrl || "/slicer/";
    this.navigateSlicerFrame(url);
  }

  private updatePrintStripState(): void {
    const url = this.health.bambuddy_url;
    if (url) {
      this.printStripText.textContent = `Bambuddy: ${url}`;
      this.printOpenTabLink.href = url;
      this.printOpenTabLink.classList.remove("hidden");
      this.printReloadBtn.disabled = false;
      this.printEmpty.classList.add("hidden");
      this.printFrame.classList.remove("hidden");
    } else {
      this.printStripText.textContent = "Bambuddy (not configured)";
      this.printOpenTabLink.href = "#";
      this.printOpenTabLink.classList.add("hidden");
      this.printReloadBtn.disabled = true;
      this.printEmpty.classList.remove("hidden");
      this.printFrame.classList.add("hidden");
    }
  }

  private syncPrintFrame(): void {
    this.updatePrintStripState();
    const url = this.health.bambuddy_url;
    if (!url) return;
    if (this.currentPrintUrl !== url) {
      this.currentPrintUrl = url;
      this.printFrame.src = url;
    }
  }

  private reloadPrintFrame(): void {
    const url = this.currentPrintUrl || this.health.bambuddy_url;
    if (!url) return;
    this.currentPrintUrl = url;
    this.printFrame.src = url;
  }

  private updateStatusSuccess(render: DecodedRender): void {
    const { meta } = render;
    const degraded = meta.fidelity !== "analytic" || meta.degradations.length > 0;
    this.statusBar.className = `statusbar${degraded ? " degraded" : ""}`;
    const pillClass = degraded ? "degraded" : "analytic";
    const degSummary =
      meta.degradations.length > 0
        ? ` · ${escapeHtml(meta.degradations[0].message)}`
        : "";
    this.statusBar.innerHTML = `
      <span class="fidelity-pill ${pillClass}">${escapeHtml(meta.fidelity)}</span>
      <span>${escapeHtml(meta.backend)}</span>
      <span>${meta.triangles.toLocaleString()} tris (${meta.vertices.toLocaleString()} verts)</span>
      <span>${meta.elapsed_ms.toFixed(1)} ms</span>
      <span>${degSummary}</span>
    `;
  }

  private updateStatusError(message: string): void {
    this.statusBar.className = "statusbar error";
    this.statusBar.innerHTML = `
      <span class="fidelity-pill error">error</span>
      <span>${escapeHtml(message)}</span>
    `;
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

  private log(level: "info" | "warn" | "error", text: string): void {
    const row = document.createElement("div");
    row.className = `console-line ${level}`;
    const stamp = new Date().toLocaleTimeString();
    row.textContent = `[${stamp}] ${text}`;
    this.consoleBody.appendChild(row);
    this.consoleBody.scrollTop = this.consoleBody.scrollHeight;
  }

  private async handleExport(format: "stl" | "step"): Promise<void> {
    if (!this.docs.activeProjectId || !this.docs.activeFilePath) return;
    if (!isEditableCadFile(this.docs.activeFilePath)) return;
    const language = languageForPath(this.docs.activeFilePath);
    const params = {
      project: this.docs.activeProjectId,
      file: this.docs.activeFilePath,
      source: this.docs.source,
      language,
    };
    try {
      const result =
        format === "stl"
          ? await this.api.exportStl(params)
          : await this.api.exportStep(params);
      triggerBlobDownload(result.blob, result.filename);
      this.log("info", `Downloaded ${result.filename}`);
    } catch (err) {
      this.log("error", `${format.toUpperCase()} export failed: ${String(err)}`);
    }
  }

  private async handleConvertToOcad(): Promise<void> {
    if (!this.docs.activeProjectId || !this.docs.activeFilePath) return;
    if (languageForPath(this.docs.activeFilePath) !== "openscad") return;
    try {
      const convertedSource = await this.api.convertScadToOcad({
        project: this.docs.activeProjectId,
        file: this.docs.activeFilePath,
        source: this.docs.source,
      });
      const targetName =
        this.docs.activeFilePath.replace(/\.scad$/i, "") + ".ocad";
      await this.api.writeProjectFile(
        this.docs.activeProjectId,
        targetName,
        convertedSource,
        false
      );
      await this.refreshProjects();
      await this.docs.openFile(this.docs.activeProjectId, targetName);
      this.log("info", `Converted ${this.docs.activeFilePath} to ${targetName}`);
    } catch (err) {
      this.log("error", `Convert to OCAD failed: ${String(err)}`);
    }
  }

  private triggerSlicerAutoSlice(): void {
    const attempt = this.slicer.nextAutoSliceAttempt();
    const startPolling = (): void => {
      const deadline = Date.now() + 20000;
      const tick = (): void => {
        if (!this.slicer.isCurrentAutoSliceAttempt(attempt)) return;
        if (Date.now() > deadline) {
          this.log("warn", "Timed out waiting for PancakeSlicer Slice plate button");
          return;
        }
        let doc: Document | null = null;
        try {
          doc = this.slicerFrame.contentDocument;
        } catch (err) {
          this.log("warn", `Cannot access PancakeSlicer iframe: ${String(err)}`);
          return;
        }
        if (doc) {
          const buttons = Array.from(doc.querySelectorAll("button"));
          const sliceBtn = buttons.find((btn) => {
            const label =
              btn.textContent?.replace(/\s+/g, " ").trim().toLowerCase() ?? "";
            return (label === "slice plate" || label === "slice") && !btn.disabled;
          });
          if (sliceBtn) {
            sliceBtn.click();
            this.log("info", "Triggered Slice plate in PancakeSlicer UI");
            return;
          }
        }
        window.setTimeout(tick, 250);
      };
      window.setTimeout(tick, 250);
    };
    this.slicerFrame.addEventListener(
      "load",
      () => {
        if (this.slicer.isCurrentAutoSliceAttempt(attempt)) {
          startPolling();
        }
      },
      { once: true }
    );
  }

  private async handleSendToSlicer(
    overrides?: SlicerOverrides,
    autoSlice = false
  ): Promise<void> {
    if (!this.docs.activeProjectId || !this.docs.activeFilePath) return;
    if (!isEditableCadFile(this.docs.activeFilePath)) return;

    const projectId = this.docs.activeProjectId;
    const filePath = this.docs.activeFilePath;
    const sentSource = this.docs.source;

    this.slicerBtn.disabled = true;
    this.sliceResyncBtn.disabled = true;
    try {
      const res = await this.slicer.send(
        this.api,
        {
          projectId,
          filePath,
          source: sentSource,
          language: languageForPath(filePath),
          overrides,
          autoSlice,
        },
        {
          beforeSend: () => this.docs.flushAutoSave(false),
          onStateChange: () => this.updateSlicerStaleUI(),
        }
      );
      if (!res) return;

      const project = this.projects.find((p) => p.id === projectId);
      if (project) {
        project.pancake_project_id = res.pancake_project_id;
      }
      if (this.docs.activeProjectId === projectId) {
        this.slicer.setCurrentUrl(res.slicer_url);
        this.sliceOpenTabLink.href = res.slicer_url;
      }
      if (this.mode !== "slice") {
        this.setMode("slice");
      }
      if (this.docs.activeProjectId === projectId) {
        if (autoSlice) {
          this.triggerSlicerAutoSlice();
        }
        this.navigateSlicerFrame(res.slicer_url);
      }
      this.log(
        "info",
        `Sent to Slicer (${res.triangles.toLocaleString()} tris, sha256 ${res.sha256.slice(0, 8)})`
      );
      if (res.warning) {
        this.log("warn", res.warning);
      }
    } catch (err) {
      this.log("error", `Send to Slicer failed: ${String(err)}`);
    } finally {
      this.slicerBtn.disabled = false;
      this.sliceResyncBtn.disabled = false;
      this.updateSlicerStaleUI();
      const activeId = this.docs.activeProjectId;
      if (
        activeId &&
        this.health.pancake_configured &&
        !this.chat.get(activeId).streaming &&
        this.slicer.hasPendingSlicerRefresh(activeId)
      ) {
        const pendingRefresh = this.slicer.consumePendingSlicerRefresh(activeId);
        if (pendingRefresh !== undefined) {
          this.refreshSlicerFrameFromChat(activeId, pendingRefresh);
        }
      }
    }
  }

  private refreshSlicerFrameFromChat(
    projectId: string,
    request: SlicerRefreshRequest
  ): void {
    const project = this.projects.find((p) => p.id === projectId) ?? null;
    if (project && request.pancakeProjectId) {
      project.pancake_project_id = request.pancakeProjectId;
    }
    const url = request.pancakeProjectId
      ? `/slicer/p/${encodeURIComponent(request.pancakeProjectId)}`
      : this.slicer.targetUrlForProject(project);
    this.slicer.recordSlicerUpdated(
      projectId,
      null,
      this.docs.source,
      url,
      projectId === this.docs.activeProjectId
    );
    if (projectId === this.docs.activeProjectId) {
      this.sliceOpenTabLink.href = url;
      if (request.autoSlice) {
        this.triggerSlicerAutoSlice();
      }
      this.navigateSlicerFrame(url);
      this.updateSlicerStaleUI();
    }
  }

  private triggerFileUpload(): void {
    if (!this.docs.activeProjectId) return;
    this.uploadInput.value = "";
    this.uploadInput.click();
  }

  private async handleUploadInputChange(): Promise<void> {
    const projectId = this.docs.activeProjectId;
    const file = this.uploadInput.files?.[0];
    if (!projectId || !file) return;

    try {
      const buf = await file.arrayBuffer();
      const res = await this.api.uploadProjectFile(projectId, file.name, buf);
      this.log("info", `Uploaded ${res.path} (${res.bytes.toLocaleString()} bytes)`);
      await this.refreshProjects();
      if (isEditableCadFile(res.path)) {
        await this.docs.openFile(projectId, res.path);
      }
    } catch (err) {
      this.log("error", `Upload failed: ${String(err)}`);
    }
  }

  private async refreshProjects(): Promise<void> {
    try {
      this.projects = await this.api.listProjects();
      this.renderSidebar();
      this.updateHeaderState();
      this.updateSyncBadge();
    } catch (err) {
      this.log("error", `Failed to refresh projects: ${String(err)}`);
    }
  }

  private async restoreChatForProject(projectId: string): Promise<void> {
    if (this.chat.get(projectId).streaming) return;
    try {
      const thread = await this.api.getProjectChat(projectId);
      this.chat.setLoaded(projectId, thread);
      if (this.docs.activeProjectId === projectId) {
        this.updateChatUI();
      }
    } catch (err) {
      this.log("warn", `Failed to load chat for ${projectId}: ${String(err)}`);
    }
  }

  private updateChatUI(): void {
    const project = this.activeProject();
    const state = project ? this.chat.get(project.id) : null;
    const unavailable = !this.chatInfo.available;

    if (!project) {
      this.chatNotice.textContent = "Select or create a project to start chatting.";
      this.chatNotice.classList.remove("hidden");
    } else if (unavailable) {
      this.chatNotice.textContent = "Claude chat is not available on this server.";
      this.chatNotice.classList.remove("hidden");
    } else {
      this.chatNotice.classList.add("hidden");
    }

    const streaming = Boolean(state?.streaming);
    this.chatInput.disabled = !project || unavailable || streaming;
    this.chatSendBtn.disabled = !project || unavailable || streaming;
    this.chatNewBtn.disabled = !project || streaming;
    this.chatStopBtn.classList.toggle("hidden", !streaming);

    this.chatMessagesEl.innerHTML = "";
    if ((!state || state.messages.length === 0) && !streaming) {
      const empty = document.createElement("div");
      empty.className = "chat-empty";
      empty.textContent = !project
        ? "Select a project to chat with Claude."
        : unavailable
        ? "Chat is unavailable."
        : "Ask Claude to inspect, edit, or prepare this project for printing.";
      this.chatMessagesEl.appendChild(empty);
      return;
    }

    for (const msg of state?.messages ?? []) {
      const el = document.createElement("div");
      el.className = `chat-msg ${msg.role}`;
      if (msg.role === "assistant") {
        el.appendChild(renderMarkdown(msg.text));
      } else if (msg.role === "tool") {
        const info = describeToolCall(msg.text, msg.toolName, msg.toolInput);
        el.title = info.rawName;
        el.appendChild(renderToolMessage(info));
      } else {
        el.textContent = msg.text;
      }
      this.chatMessagesEl.appendChild(el);
    }

    if (streaming) {
      const thinking = document.createElement("div");
      thinking.className = "chat-thinking";
      thinking.setAttribute("role", "status");
      thinking.setAttribute("aria-live", "polite");
      const spinner = document.createElement("span");
      spinner.className = "chat-spinner";
      spinner.setAttribute("aria-hidden", "true");
      const label = document.createElement("span");
      label.textContent = "Thinking…";
      thinking.append(spinner, label);
      this.chatMessagesEl.appendChild(thinking);
    }

    this.chatMessagesEl.scrollTop = this.chatMessagesEl.scrollHeight;
  }

  private async handleChatSend(): Promise<void> {
    const projectId = this.docs.activeProjectId;
    if (!projectId || !this.chatInfo.available) return;
    if (this.chat.get(projectId).streaming) return;

    const prompt = this.chatInput.value.trim();
    if (!prompt) return;

    await this.docs.flushAutoSave(false);

    this.chatInput.value = "";
    const state = this.chat.beginSend(projectId, prompt);
    this.updateChatUI();

    try {
      const res = await this.api.sendProjectChat(projectId, {
        prompt,
        active_file: this.docs.activeFilePath ?? undefined,
        active_mode: this.mode,
        model: this.chatModelSelect.value || undefined,
        session_id: state.sessionId,
      });
      this.chat.setRequestId(projectId, res.request_id);
    } catch (err) {
      this.chat.failSend(projectId, String(err));
      this.updateChatUI();
    }
  }

  private async handleChatStop(): Promise<void> {
    if (!this.docs.activeProjectId) return;
    try {
      await this.api.stopProjectChat(this.docs.activeProjectId);
    } catch (err) {
      this.log("error", `Failed to stop chat: ${String(err)}`);
    }
  }

  private async handleChatReset(): Promise<void> {
    const projectId = this.docs.activeProjectId;
    if (!projectId) return;
    try {
      await this.api.resetProjectChat(projectId);
      this.chat.reset(projectId);
      this.updateChatUI();
    } catch (err) {
      this.log("error", `Failed to reset chat: ${String(err)}`);
    }
  }

  private applyChatEffects(projectId: string, effects: ChatEffect[]): void {
    for (const effect of effects) {
      switch (effect.type) {
        case "queueSlicerRefresh":
          this.slicer.queuePendingSlicerRefresh(
            effect.projectId,
            effect.request
          );
          break;
        case "clearSlicerRefresh":
          this.slicer.clearPendingSlicerRefresh(effect.projectId);
          break;
        case "setMode":
          if (projectId === this.docs.activeProjectId) {
            this.setMode(effect.mode);
          }
          break;
        case "triggerSlicerRefresh": {
          if (
            effect.projectId !== this.docs.activeProjectId ||
            !this.health.pancake_configured
          ) {
            this.slicer.clearPendingSlicerRefresh(effect.projectId);
            break;
          }
          if (this.slicer.isSyncInFlight) {
            break;
          }
          const pendingRefresh = this.slicer.consumePendingSlicerRefresh(
            effect.projectId
          );
          if (pendingRefresh !== undefined) {
            this.refreshSlicerFrameFromChat(effect.projectId, pendingRefresh);
          }
          break;
        }
      }
    }
  }

  private handleServerEvent(ev: ServerEvent): void {
    switch (ev.kind) {
      case "chat": {
        const result = this.chat.applyEvent(ev.project, ev.request_id, ev.event);
        if (result.ignored) return;
        this.applyChatEffects(ev.project, result.effects);
        if (ev.project === this.docs.activeProjectId) {
          this.updateChatUI();
        }
        break;
      }
      case "file_changed": {
        const proj = this.projects.find((p) => p.id === ev.project);
        if (proj && !proj.files.includes(ev.path)) {
          proj.files.push(ev.path);
          proj.files.sort();
          this.renderSidebar();
        }
        if (
          ev.project === this.docs.activeProjectId &&
          ev.path === this.docs.activeFilePath &&
          ev.mtime_ms !== this.docs.lastMtimeMs
        ) {
          void this.docs.reloadActiveFileFromEvent(ev.project, ev.path);
        }
        break;
      }
      case "sync": {
        const proj = this.projects.find((p) => p.id === ev.project);
        if (proj) {
          proj.sync_status = ev.status;
          proj.sync_error = ev.message ?? null;
        }
        if (ev.project === this.docs.activeProjectId) {
          this.updateSyncBadge();
        }
        if (ev.message) {
          this.log(ev.status === "error" ? "error" : "info", `[sync] ${ev.message}`);
        }
        break;
      }
      case "slicer_updated": {
        const proj = this.projects.find((p) => p.id === ev.project);
        if (proj) {
          proj.pancake_project_id = ev.pancake_project_id;
        }
        const isActive = ev.project === this.docs.activeProjectId;
        this.slicer.recordSlicerUpdated(
          ev.project,
          isActive ? this.docs.activeFilePath : null,
          this.docs.source,
          ev.slicer_url,
          isActive
        );
        if (isActive) {
          this.sliceOpenTabLink.href = ev.slicer_url;
          if (
            this.slicer.shouldReloadFrameOnSlicerUpdated(
              ev.project,
              ev.slicer_url
            )
          ) {
            this.navigateSlicerFrame(ev.slicer_url);
          }
          this.updateSlicerStaleUI();
        }
        break;
      }
    }
  }

  private showAuthModal(): void {
    this.modals.setAuthModalOpen(true);
    this.modals.openModal({
      title: "Sign In to OCAD Studio",
      closable: false,
      formId: "auth-form",
      bodyHtml: `
        <div class="modal-field">
          <label for="auth-token-input">Access token</label>
          <input type="password" id="auth-token-input" autocomplete="current-password" required />
        </div>
        <div class="modal-error hidden" id="auth-error"></div>
      `,
      footerHtml: `<button type="submit" class="primary">Sign In</button>`,
    });
    const input = document.getElementById("auth-token-input") as HTMLInputElement;
    const errorEl = document.getElementById("auth-error")!;
    const form = document.getElementById("auth-form") as HTMLFormElement;
    input.focus();
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      void (async () => {
        errorEl.classList.add("hidden");
        try {
          await this.api.login(input.value.trim());
          this.modals.close();
          await this.bootstrapSession();
        } catch (err) {
          errorEl.textContent =
            err instanceof ApiError && err.status === 401
              ? "Invalid access token."
              : String(err);
          errorEl.classList.remove("hidden");
        }
      })();
    });
  }

  private showNewProjectModal(): void {
    this.modals.openModal({
      title: "New Project",
      formId: "new-project-form",
      bodyHtml: `
        <div class="modal-field">
          <label for="proj-name-input">Project name</label>
          <input type="text" id="proj-name-input" placeholder="my-bracket" required />
        </div>
        <div class="modal-field">
          <label for="proj-lang-select">Initial file language</label>
          <select id="proj-lang-select">
            <option value="ocad">OCAD (.ocad)</option>
            <option value="openscad">OpenSCAD (.scad)</option>
          </select>
        </div>
        <div class="modal-error hidden" id="proj-error"></div>
      `,
      footerHtml: `
        <button type="button" id="modal-cancel">Cancel</button>
        <button type="submit" class="primary">Create</button>
      `,
    });
    const nameInput = document.getElementById("proj-name-input") as HTMLInputElement;
    const langSelect = document.getElementById("proj-lang-select") as HTMLSelectElement;
    const errorEl = document.getElementById("proj-error")!;
    nameInput.focus();
    document.getElementById("new-project-form")!.addEventListener("submit", (e) => {
      e.preventDefault();
      void (async () => {
        const name = nameInput.value.trim();
        if (!name) return;
        const language = langSelect.value as DocumentLanguage;
        const ext = language === "openscad" ? ".scad" : ".ocad";
        try {
          const created = await this.api.createProject({
            name,
            initial_file: `main${ext}`,
            language,
          });
          this.modals.close();
          await this.refreshProjects();
          await this.selectProject(created.id, pickInitialFile(created.files));
        } catch (err) {
          errorEl.textContent = String(err);
          errorEl.classList.remove("hidden");
        }
      })();
    });
  }

  private showNewFileModal(): void {
    const projectId = this.docs.activeProjectId;
    if (!projectId) return;
    this.modals.openModal({
      title: "New File",
      formId: "new-file-form",
      bodyHtml: `
        <div class="modal-field">
          <label for="file-name-input">File name</label>
          <input type="text" id="file-name-input" placeholder="part.ocad" required />
        </div>
        <div class="modal-error hidden" id="file-error"></div>
      `,
      footerHtml: `
        <button type="button" id="modal-cancel">Cancel</button>
        <button type="submit" class="primary">Create</button>
      `,
    });
    const input = document.getElementById("file-name-input") as HTMLInputElement;
    const errorEl = document.getElementById("file-error")!;
    input.focus();
    document.getElementById("new-file-form")!.addEventListener("submit", (e) => {
      e.preventDefault();
      void (async () => {
        let filename = input.value.trim();
        if (!filename) return;
        if (!filename.includes(".")) {
          filename += ".ocad";
        }
        const initial =
          languageForPath(filename) === "openscad"
            ? "cube([20, 20, 20], center = true);\n"
            : DEFAULT_OCAD_SOURCE;
        try {
          await this.api.writeProjectFile(projectId, filename, initial, false);
          this.modals.close();
          await this.refreshProjects();
          await this.docs.openFile(projectId, filename);
        } catch (err) {
          errorEl.textContent = String(err);
          errorEl.classList.remove("hidden");
        }
      })();
    });
  }

  private showRenameFileModal(projectId: string, currentPath: string): void {
    this.modals.openModal({
      title: "Rename File",
      formId: "rename-file-form",
      bodyHtml: `
        <div class="modal-field">
          <label for="rename-input">New path</label>
          <input type="text" id="rename-input" required />
        </div>
        <div class="modal-error hidden" id="rename-error"></div>
      `,
      footerHtml: `
        <button type="button" id="modal-cancel">Cancel</button>
        <button type="submit" class="primary">Rename</button>
      `,
    });
    const input = document.getElementById("rename-input") as HTMLInputElement;
    const errorEl = document.getElementById("rename-error")!;
    input.value = currentPath;
    input.focus();
    input.select();
    document.getElementById("rename-file-form")!.addEventListener("submit", (e) => {
      e.preventDefault();
      void (async () => {
        const nextPath = input.value.trim();
        if (!nextPath || nextPath === currentPath) {
          this.modals.close();
          return;
        }
        try {
          await this.api.renameProjectFile(projectId, currentPath, nextPath);
          this.docs.deleteFileCache(projectId, currentPath);
          this.slicer.deleteFile(projectId, currentPath);
          this.modals.close();
          await this.refreshProjects();
          if (
            this.docs.activeProjectId === projectId &&
            this.docs.activeFilePath === currentPath
          ) {
            await this.docs.openFile(projectId, nextPath);
          }
        } catch (err) {
          errorEl.textContent = String(err);
          errorEl.classList.remove("hidden");
        }
      })();
    });
  }

  private showConfirmDeleteFile(projectId: string, filePath: string): void {
    this.modals.confirmModal({
      title: "Delete File",
      messageHtml: `Delete <strong>${escapeHtml(filePath)}</strong> from this project?`,
      confirmLabel: "Delete",
      onConfirm: async () => {
        try {
          await this.api.deleteProjectFile(projectId, filePath);
          this.docs.deleteFileCache(projectId, filePath);
          this.slicer.deleteFile(projectId, filePath);
          this.modals.close();
          await this.refreshProjects();
          if (
            this.docs.activeProjectId === projectId &&
            this.docs.activeFilePath === filePath
          ) {
            const proj = this.activeProject();
            const next = pickInitialFile(proj?.files ?? []);
            if (next) {
              await this.docs.openFile(projectId, next);
            } else {
              this.docs.clearActiveDocument();
            }
          }
        } catch (err) {
          this.modals.close();
          this.log("error", `Delete file failed: ${String(err)}`);
        }
      },
    });
  }

  private showConfirmDeleteProject(project: ProjectSummary): void {
    this.modals.confirmModal({
      title: "Delete Project",
      messageHtml: `Delete project <strong>${escapeHtml(project.name)}</strong> and all its files?`,
      confirmLabel: "Delete",
      onConfirm: async () => {
        try {
          await this.api.deleteProject(project.id);
          this.chat.delete(project.id);
          this.docs.deleteProjectCache(project.id);
          this.slicer.deleteProject(project.id);
          this.modals.close();
          await this.refreshProjects();
          if (this.docs.activeProjectId === project.id) {
            const next = this.projects[0] ?? null;
            if (next) {
              await this.selectProject(next.id, null);
            } else {
              this.docs.clearActiveDocument({ clearProject: true });
            }
          }
        } catch (err) {
          this.modals.close();
          this.log("error", `Delete project failed: ${String(err)}`);
        }
      },
    });
  }

  private showManyfoldModal(): void {
    const project = this.activeProject();
    this.modals.openModal({
      title: "Manyfold Library & Sync",
      wide: true,
      bodyHtml: `
        ${
          project
            ? `
          <div class="manyfold-sync-row">
            <div>
              <strong>${escapeHtml(project.name)}</strong>
              <span class="sidebar-item-meta"> (${escapeHtml(project.sync_status)})</span>
            </div>
            <div class="manyfold-sync-actions">
              <button id="mf-pull" ${project.manyfold_id ? "" : "disabled"}>Pull</button>
              <button id="mf-push" class="primary">Push</button>
            </div>
          </div>
        `
            : ""
        }
        <div class="manyfold-search-row">
          <input type="text" id="mf-search" placeholder="Search Manyfold models..." />
          <button id="mf-search-btn">Search</button>
        </div>
        <div class="modal-error hidden" id="mf-error"></div>
        <div class="manyfold-list" id="mf-list">
          <div class="sidebar-empty">Loading models…</div>
        </div>
      `,
      footerHtml: `<button type="button" id="modal-cancel">Close</button>`,
    });

    const listEl = document.getElementById("mf-list")!;
    const errorEl = document.getElementById("mf-error")!;
    const searchInput = document.getElementById("mf-search") as HTMLInputElement;

    const renderModels = (models: ManyfoldModel[]) => {
      listEl.innerHTML = "";
      if (models.length === 0) {
        const empty = document.createElement("div");
        empty.className = "sidebar-empty";
        empty.textContent = "No matching models found.";
        listEl.appendChild(empty);
        return;
      }
      for (const m of models) {
        const row = document.createElement("div");
        row.className = "manyfold-item";
        const info = document.createElement("div");
        info.className = "manyfold-item-info";
        const title = document.createElement("div");
        title.className = "manyfold-item-name";
        title.textContent = m.name;
        const sub = document.createElement("div");
        sub.className = "manyfold-item-sub";
        const meta: string[] = [];
        if (m.slug) meta.push(m.slug);
        if (m.files.length > 0) {
          meta.push(`${m.files.length} ${m.files.length === 1 ? "file" : "files"}`);
        }
        sub.textContent = meta.join(" · ");
        info.appendChild(title);
        info.appendChild(sub);

        const openBtn = document.createElement("button");
        openBtn.className = "primary";
        openBtn.textContent = "Open";
        openBtn.addEventListener("click", () => {
          openBtn.disabled = true;
          void (async () => {
            try {
              const opened = await this.api.openManyfoldModel(m.id);
              this.modals.close();
              await this.refreshProjects();
              await this.selectProject(opened.id, pickInitialFile(opened.files));
            } catch (err) {
              openBtn.disabled = false;
              errorEl.textContent = String(err);
              errorEl.classList.remove("hidden");
            }
          })();
        });

        row.appendChild(info);
        row.appendChild(openBtn);
        listEl.appendChild(row);
      }
    };

    const loadModels = async (q?: string) => {
      errorEl.classList.add("hidden");
      try {
        const models = await this.api.listManyfoldModels(q);
        renderModels(models);
      } catch (err) {
        listEl.innerHTML = "";
        errorEl.textContent = String(err);
        errorEl.classList.remove("hidden");
      }
    };

    document.getElementById("mf-search-btn")!.addEventListener("click", () => {
      void loadModels(searchInput.value.trim() || undefined);
    });
    searchInput.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        void loadModels(searchInput.value.trim() || undefined);
      }
    });

    if (project) {
      document.getElementById("mf-pull")?.addEventListener("click", () => {
        void (async () => {
          try {
            await this.api.syncPull(project.id);
            await this.refreshProjects();
            if (this.docs.activeFilePath) {
              await this.docs.openFile(project.id, this.docs.activeFilePath);
            }
            this.log("info", `Pulled ${project.name} from Manyfold`);
          } catch (err) {
            errorEl.textContent = String(err);
            errorEl.classList.remove("hidden");
          }
        })();
      });
      document.getElementById("mf-push")?.addEventListener("click", () => {
        void (async () => {
          try {
            await this.docs.flushAutoSave(false);
            await this.api.syncPush(project.id);
            await this.refreshProjects();
            this.log("info", `Pushed ${project.name} to Manyfold`);
          } catch (err) {
            errorEl.textContent = String(err);
            errorEl.classList.remove("hidden");
          }
        })();
      });
    }

    void loadModels();
  }
}

window.addEventListener("DOMContentLoaded", () => {
  const app = new OcadWebApp();
  void app.init();
});
