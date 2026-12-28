import "./styles.css";
import { CodeEditor } from "./editor";
import {
  ApiError,
  convertScadToOcad,
  createProject,
  deleteProject,
  deleteProjectFile,
  exportStep,
  exportStl,
  getChatInfo,
  getHealth,
  getProjectChat,
  listManyfoldModels,
  listProjects,
  login,
  openManyfoldModel,
  readProjectFile,
  renameProjectFile,
  renderModel,
  resetProjectChat,
  sendProjectChat,
  sendToSlicer,
  setUnauthorizedHandler,
  stopProjectChat,
  subscribeEvents,
  syncPull,
  syncPush,
  uploadProjectFile,
  writeProjectFile,
} from "./ipc";
import { renderMarkdown } from "./markdown";
import type {
  ChatInfo,
  ChatMessage,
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

const DEFAULT_OCAD_SOURCE = `cube ~size:(v 20. 20. 20.) ()
`;

interface ProjectChatState {
  sessionId: string | null;
  messages: ChatMessage[];
  streaming: boolean;
  activeRequestId: string | null;
  loaded: boolean;
}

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

function languageForPath(path: string): DocumentLanguage {
  return path.toLowerCase().endsWith(".scad") ? "openscad" : "ocad";
}

function isEditableCadFile(path: string): boolean {
  const lower = path.toLowerCase();
  return (
    lower.endsWith(".ocad") ||
    lower.endsWith(".ml") ||
    lower.endsWith(".scad")
  );
}

function fileExtLabel(path: string): string {
  const idx = path.lastIndexOf(".");
  return idx >= 0 ? path.slice(idx).toLowerCase() : "";
}

function pickInitialFile(files: string[]): string | null {
  if (files.length === 0) return null;
  const preferred = files.find((f) => isEditableCadFile(f));
  return preferred ?? files[0];
}

function escapeHtml(text: string): string {
  const div = document.createElement("div");
  div.textContent = text;
  return div.innerHTML;
}

interface SlicerOverrides {
  printer?: string;
  process?: string;
  settings?: Record<string, unknown>;
}

function extractSlicerOverrides(
  input?: Record<string, unknown>
): SlicerOverrides {
  if (!input) return {};
  const out: SlicerOverrides = {};
  if (typeof input.printer === "string" && input.printer.trim()) {
    out.printer = input.printer.trim();
  }
  if (typeof input.process === "string" && input.process.trim()) {
    out.process = input.process.trim();
  }
  if (
    input.settings &&
    typeof input.settings === "object" &&
    !Array.isArray(input.settings)
  ) {
    out.settings = input.settings as Record<string, unknown>;
  }
  return out;
}

class OcadWebApp {
  private health: HealthInfo = {
    ok: true,
    manyfold_configured: false,
    pancake_configured: false,
    bambuddy_configured: false,
    bambuddy_url: null,
    auth_required: false,
  };
  private projects: ProjectSummary[] = [];
  private activeProjectId: string | null = null;
  private activeFilePath: string | null = null;
  private source = DEFAULT_OCAD_SOURCE;
  private savedSource = DEFAULT_OCAD_SOURCE;
  private lastMtimeMs: number | null = null;
  private dirty = false;
  private mode: StudioMode = "design";
  private sidebarOpen = true;
  private chatOpen = true;
  private leftTab: "chat" | "code" = "chat";
  private consoleOpen = false;
  private tessellationDeg = 15;
  private axesVisible = true;
  private compassVisible = true;
  private sseConnected = true;
  private lastSentSourceByProject = new Map<string, string>();
  private lastRenderByFile = new Map<string, DecodedRender>();
  private slicerUrlByProject = new Map<string, string>();
  private slicerSyncInFlight = false;
  private autoSliceAttempt = 0;
  private currentSlicerUrl = "";
  private currentPrintUrl = "";
  private renderSeq = 0;
  private renderDebounceTimer: number | null = null;
  private autoSaveTimer: number | null = null;
  private saveInFlight: Promise<void> | null = null;
  private indicatorTimer: number | null = null;
  private isRendering = false;
  private unsubscribeEvents: (() => void) | null = null;
  private authModalOpen = false;
  private chatInfo: ChatInfo = { available: false, models: [] };
  private chatStateByProject = new Map<string, ProjectChatState>();
  private pendingAutoSliceSync = new Map<string, SlicerOverrides>();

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
  private modalRoot!: HTMLElement;

  async init(): Promise<void> {
    this.sidebarOpen = readStorage(STORAGE_SIDEBAR_OPEN_KEY) !== "0";
    this.chatOpen = readStorage(STORAGE_CHAT_OPEN_KEY) !== "0";
    this.leftTab = readStorage(STORAGE_LEFT_TAB_KEY) === "code" ? "code" : "chat";

    this.buildDOM();

    this.editor = new CodeEditor(
      this.editorHost,
      this.source,
      "ocad",
      (nextSource) => this.onSourceChanged(nextSource)
    );
    this.viewport = new CadViewport(this.viewportPane);

    this.setupChatSplitter();
    this.setupKeyboardShortcuts();
    this.setupGlobalDismiss();
    this.applySidebarVisibility();
    this.applyChatVisibility();
    this.applyLeftTabVisibility();
    this.applyModeVisibility();

    setUnauthorizedHandler(() => {
      if (!this.authModalOpen) {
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
    this.modalRoot = document.getElementById("modal-root")!;

    this.sidebarBtn.addEventListener("click", () => this.toggleSidebar());
    this.modeDesignBtn.addEventListener("click", () => this.setMode("design"));
    this.modeSliceBtn.addEventListener("click", () => this.setMode("slice"));
    this.modePrintBtn.addEventListener("click", () => this.setMode("print"));
    this.newFileBtn.addEventListener("click", () => this.showNewFileModal());
    this.uploadStepBtn.addEventListener("click", () => this.triggerFileUpload());
    this.saveBtn.addEventListener("click", () => void this.flushAutoSave(true));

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
      this.tessellationDeg = Number(this.tessSelect.value);
      this.scheduleRender(0);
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
        void this.flushAutoSave(true);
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
      this.health = await getHealth();
    } catch (err) {
      this.log("error", `Failed to reach backend: ${String(err)}`);
    }

    this.updateManyfoldVisibility();
    this.updatePrintStripState();

    try {
      this.projects = await listProjects();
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
          const opened = await openManyfoldModel(urlManyfold);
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
    this.unsubscribeEvents = subscribeEvents(
      (event) => this.handleServerEvent(event),
      (connected) => {
        this.sseConnected = connected;
        this.updateSyncBadge();
      }
    );
  }

  private async loadChatInfo(): Promise<void> {
    try {
      this.chatInfo = await getChatInfo();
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
    if (!this.activeProjectId) return null;
    return this.projects.find((p) => p.id === this.activeProjectId) ?? null;
  }

  private persistSelection(): void {
    const url = new URL(window.location.href);
    if (this.activeProjectId) {
      writeStorage(STORAGE_PROJECT_KEY, this.activeProjectId);
      url.searchParams.set("project", this.activeProjectId);
    } else {
      url.searchParams.delete("project");
    }
    if (this.activeFilePath) {
      writeStorage(STORAGE_FILE_KEY, this.activeFilePath);
      url.searchParams.set("file", this.activeFilePath);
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

  private getChatState(projectId: string): ProjectChatState {
    let state = this.chatStateByProject.get(projectId);
    if (!state) {
      state = {
        sessionId: null,
        messages: [],
        streaming: false,
        activeRequestId: null,
        loaded: false,
      };
      this.chatStateByProject.set(projectId, state);
    }
    return state;
  }

  private async selectProject(
    projectId: string,
    filePath: string | null
  ): Promise<void> {
    if (this.activeProjectId && this.activeProjectId !== projectId && this.dirty) {
      await this.flushAutoSave(false);
    }

    this.activeProjectId = projectId;
    const project = this.activeProject();
    const nextFile =
      filePath && project?.files.includes(filePath)
        ? filePath
        : pickInitialFile(project?.files ?? []);

    this.activeFilePath = null;
    this.persistSelection();
    this.renderSidebar();
    this.updateHeaderState();
    this.updateSyncBadge();
    this.updateSlicerStaleUI();
    this.syncSlicerFrameForActiveProject();

    void this.restoreChatForProject(projectId);
    this.updateChatUI();

    if (nextFile) {
      await this.openFile(projectId, nextFile);
    } else {
      this.source = "";
      this.savedSource = "";
      this.dirty = false;
      this.editor.setDocument("", "ocad");
      this.measurementsBadge.classList.add("hidden");
      this.updateHeaderState();
    }
  }

  private async openFile(projectId: string, filePath: string): Promise<void> {
    if (
      this.activeProjectId === projectId &&
      this.activeFilePath &&
      this.activeFilePath !== filePath &&
      this.dirty
    ) {
      await this.flushAutoSave(false);
    }

    try {
      const content = await readProjectFile(projectId, filePath);
      if (this.activeProjectId !== projectId) return;

      this.activeFilePath = content.path;
      this.source = content.contents;
      this.savedSource = content.contents;
      this.lastMtimeMs = content.mtime_ms;
      this.dirty = false;

      if (isEditableCadFile(content.path)) {
        const lang = languageForPath(content.path);
        this.editor.setDocument(content.contents, lang);
        this.langBadge.textContent = lang === "openscad" ? ".scad" : ".ocad";
        this.langBadge.classList.remove("hidden");
      } else {
        this.editor.setDocument(content.contents, "ocad");
        this.langBadge.textContent = fileExtLabel(content.path) || "file";
        this.langBadge.classList.remove("hidden");
      }

      this.persistSelection();
      this.renderSidebar();
      this.updateHeaderState();
      this.updateSlicerStaleUI();

      const cacheKey = `${projectId}:${content.path}`;
      const cached = this.lastRenderByFile.get(cacheKey);
      if (cached && isEditableCadFile(content.path)) {
        this.viewport.setMesh(cached.positions, cached.indices);
        this.updateMeasurements();
        this.updateStatusSuccess(cached);
      } else if (isEditableCadFile(content.path)) {
        this.measurementsBadge.classList.add("hidden");
        this.scheduleRender(0);
      } else {
        this.measurementsBadge.classList.add("hidden");
        this.statusBar.className = "statusbar";
        this.statusBar.textContent = `Viewing ${content.path}`;
      }
    } catch (err) {
      this.log("error", `Failed to open ${filePath}: ${String(err)}`);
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
        row.className = `sidebar-item${proj.id === this.activeProjectId ? " active" : ""}`;
        row.addEventListener("click", () => {
          if (proj.id !== this.activeProjectId) {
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
      row.className = `sidebar-item${file === this.activeFilePath ? " active" : ""}`;
      row.addEventListener("click", () => {
        void this.openFile(activeProj.id, file);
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

    const hasFile = Boolean(this.activeFilePath);
    const editable = hasFile && isEditableCadFile(this.activeFilePath!);
    const isScad =
      hasFile && languageForPath(this.activeFilePath!) === "openscad";

    this.saveBtn.disabled = !hasFile;
    this.exportBtn.disabled = !editable;
    this.slicerBtn.disabled = !editable;
    this.convertBtn.classList.toggle("hidden", !isScad);

    this.headerTitle.innerHTML = "";
    const projSpan = document.createElement("span");
    projSpan.textContent = project.name;
    this.headerTitle.appendChild(projSpan);

    if (this.activeFilePath) {
      const sep = document.createElement("span");
      sep.textContent = "/";
      this.headerTitle.appendChild(sep);

      const fileStrong = document.createElement("strong");
      fileStrong.textContent = this.activeFilePath;
      this.headerTitle.appendChild(fileStrong);

      if (this.dirty) {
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

  private isSliceStale(): boolean {
    if (!this.activeProjectId || !this.activeFilePath) return false;
    if (!isEditableCadFile(this.activeFilePath)) return false;
    const lastSent = this.lastSentSourceByProject.get(this.activeProjectId);
    if (lastSent === undefined) return false;
    return lastSent !== this.source;
  }

  private updateSlicerStaleUI(): void {
    const stale = this.isSliceStale();
    this.slicerStaleDot.classList.toggle("hidden", !stale);
    this.sliceStrip.classList.toggle("stale", stale);
    this.sliceResyncBtn.classList.toggle("hidden", !stale);
    const project = this.activeProject();
    if (this.slicerSyncInFlight) {
      this.sliceStripText.textContent = "Sending model to Slicer…";
    } else if (stale) {
      this.sliceStripText.textContent = "Design changed — Re-sync to Slicer";
    } else if (project?.pancake_project_id) {
      this.sliceStripText.textContent = `Slicer project: ${project.pancake_project_id}`;
    } else {
      this.sliceStripText.textContent = "PancakeSlicer workspace";
    }
  }

  private maybeAutoSendToSlicer(): void {
    if (!this.health.pancake_configured) return;
    if (this.slicerSyncInFlight) return;
    if (!this.activeProjectId || !this.activeFilePath) return;
    if (!isEditableCadFile(this.activeFilePath)) return;
    const project = this.activeProject();
    if (!project) return;
    if (project.pancake_project_id || this.slicerUrlByProject.has(project.id)) {
      return;
    }
    void this.handleSendToSlicer();
  }

  private syncSlicerFrameForActiveProject(): void {
    const project = this.activeProject();
    const cachedUrl = project
      ? this.slicerUrlByProject.get(project.id)
      : undefined;
    const targetUrl =
      cachedUrl ??
      (project?.pancake_project_id
        ? `/slicer/p/${encodeURIComponent(project.pancake_project_id)}`
        : "/slicer/");

    this.sliceOpenTabLink.href = targetUrl;
    if (this.currentSlicerUrl !== targetUrl) {
      this.currentSlicerUrl = targetUrl;
      this.slicerFrame.src = targetUrl;
    }
  }

  private reloadSlicerFrame(): void {
    const url = this.currentSlicerUrl || "/slicer/";
    this.slicerFrame.src = url;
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

  private onSourceChanged(nextSource: string): void {
    if (!this.activeProjectId || !this.activeFilePath) return;
    if (nextSource === this.source) return;

    this.source = nextSource;
    this.dirty = nextSource !== this.savedSource;
    this.updateHeaderState();
    this.updateSlicerStaleUI();

    if (isEditableCadFile(this.activeFilePath)) {
      this.scheduleRender(350);
    }
    this.scheduleAutoSave(500);
  }

  private scheduleAutoSave(delayMs: number): void {
    if (this.autoSaveTimer !== null) {
      window.clearTimeout(this.autoSaveTimer);
    }
    this.autoSaveTimer = window.setTimeout(() => {
      this.autoSaveTimer = null;
      void this.flushAutoSave(false);
    }, delayMs);
  }

  private async flushAutoSave(syncNow: boolean): Promise<void> {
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
        const res = await writeProjectFile(projectId, filePath, contents, syncNow);
        if (
          this.activeProjectId === projectId &&
          this.activeFilePath === filePath
        ) {
          this.lastMtimeMs = res.mtime_ms;
          if (this.source === contents) {
            this.savedSource = contents;
            this.dirty = false;
            this.updateHeaderState();
          }
        }
        const project = this.projects.find((p) => p.id === projectId);
        if (project) {
          project.sync_status = res.sync_status;
          this.updateSyncBadge();
        }
        if (syncNow) {
          this.log("info", `Saved ${filePath} (sync: ${res.sync_status})`);
        }
      } catch (err) {
        this.log("error", `Save failed for ${filePath}: ${String(err)}`);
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

  private scheduleRender(delayMs: number): void {
    if (this.renderDebounceTimer !== null) {
      window.clearTimeout(this.renderDebounceTimer);
    }
    this.renderDebounceTimer = window.setTimeout(() => {
      this.renderDebounceTimer = null;
      void this.executeRender();
    }, delayMs);
  }

  private async executeRender(): Promise<void> {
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
        this.statusBar.className = "statusbar";
        this.statusBar.textContent =
          "rendering… the viewport still shows the previous mesh";
      }
    }, 150);

    try {
      const decoded = await renderModel({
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

      this.lastRenderByFile.set(`${projectId}:${filePath}`, decoded);
      this.viewport.setMesh(decoded.positions, decoded.indices);
      this.updateMeasurements();
      this.editor.setDiagnostics(decoded.meta.diagnostics);
      this.updateStatusSuccess(decoded);

      for (const deg of decoded.meta.degradations) {
        this.log("warn", `[${deg.op}] ${deg.message}`);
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
    if (!this.activeProjectId || !this.activeFilePath) return;
    if (!isEditableCadFile(this.activeFilePath)) return;
    const language = languageForPath(this.activeFilePath);
    try {
      const filename =
        format === "stl"
          ? await exportStl({
              project: this.activeProjectId,
              file: this.activeFilePath,
              source: this.source,
              language,
            })
          : await exportStep({
              project: this.activeProjectId,
              file: this.activeFilePath,
              source: this.source,
              language,
            });
      this.log("info", `Downloaded ${filename}`);
    } catch (err) {
      this.log("error", `${format.toUpperCase()} export failed: ${String(err)}`);
    }
  }

  private async handleConvertToOcad(): Promise<void> {
    if (!this.activeProjectId || !this.activeFilePath) return;
    if (languageForPath(this.activeFilePath) !== "openscad") return;
    try {
      const convertedSource = await convertScadToOcad({
        project: this.activeProjectId,
        file: this.activeFilePath,
        source: this.source,
      });
      const targetName = this.activeFilePath.replace(/\.scad$/i, "") + ".ocad";
      await writeProjectFile(
        this.activeProjectId,
        targetName,
        convertedSource,
        false
      );
      await this.refreshProjects();
      await this.openFile(this.activeProjectId, targetName);
      this.log("info", `Converted ${this.activeFilePath} to ${targetName}`);
    } catch (err) {
      this.log("error", `Convert to OCAD failed: ${String(err)}`);
    }
  }

  private triggerSlicerAutoSlice(): void {
    const attempt = ++this.autoSliceAttempt;
    const startPolling = (): void => {
      const deadline = Date.now() + 15000;
      const tick = (): void => {
        if (attempt !== this.autoSliceAttempt) return;
        if (Date.now() > deadline) {
          this.log("warn", "Timed out waiting for PancakeSlicer Slice plate button");
          return;
        }
        let doc: Document | null = null;
        try {
          doc = this.slicerFrame.contentDocument;
        } catch {
          return;
        }
        if (doc) {
          const buttons = Array.from(doc.querySelectorAll("button"));
          const sliceBtn = buttons.find((btn) => {
            const label = btn.textContent?.trim();
            return (label === "Slice plate" || label === "Slice") && !btn.disabled;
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
        if (attempt === this.autoSliceAttempt) {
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
    if (this.slicerSyncInFlight) return;
    if (!this.activeProjectId || !this.activeFilePath) return;
    if (!isEditableCadFile(this.activeFilePath)) return;

    this.slicerSyncInFlight = true;
    this.slicerBtn.disabled = true;
    this.sliceResyncBtn.disabled = true;
    this.updateSlicerStaleUI();
    await this.flushAutoSave(false);
    const sentSource = this.source;
    const projectId = this.activeProjectId;

    try {
      const res = await sendToSlicer({
        project: projectId,
        file: this.activeFilePath,
        source: sentSource,
        language: languageForPath(this.activeFilePath),
        format: "stl",
        printer: overrides?.printer,
        process: overrides?.process,
        settings: overrides?.settings,
      });
      this.lastSentSourceByProject.set(projectId, sentSource);
      this.slicerUrlByProject.set(projectId, res.slicer_url);
      const project = this.projects.find((p) => p.id === projectId);
      if (project) {
        project.pancake_project_id = res.pancake_project_id;
      }
      if (this.activeProjectId === projectId) {
        this.currentSlicerUrl = res.slicer_url;
        this.sliceOpenTabLink.href = res.slicer_url;
        if (autoSlice) {
          this.triggerSlicerAutoSlice();
        }
        this.slicerFrame.src = res.slicer_url;
      }
      if (this.mode !== "slice") {
        this.setMode("slice");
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
      this.slicerSyncInFlight = false;
      this.slicerBtn.disabled = false;
      this.sliceResyncBtn.disabled = false;
      this.updateSlicerStaleUI();
    }
  }

  private triggerFileUpload(): void {
    if (!this.activeProjectId) return;
    this.uploadInput.value = "";
    this.uploadInput.click();
  }

  private async handleUploadInputChange(): Promise<void> {
    const projectId = this.activeProjectId;
    const file = this.uploadInput.files?.[0];
    if (!projectId || !file) return;

    try {
      const buf = await file.arrayBuffer();
      const res = await uploadProjectFile(projectId, file.name, buf);
      this.log("info", `Uploaded ${res.path} (${res.bytes.toLocaleString()} bytes)`);
      await this.refreshProjects();
      if (isEditableCadFile(res.path)) {
        await this.openFile(projectId, res.path);
      }
    } catch (err) {
      this.log("error", `Upload failed: ${String(err)}`);
    }
  }

  private async refreshProjects(): Promise<void> {
    try {
      this.projects = await listProjects();
      this.renderSidebar();
      this.updateHeaderState();
      this.updateSyncBadge();
    } catch (err) {
      this.log("error", `Failed to refresh projects: ${String(err)}`);
    }
  }

  private async restoreChatForProject(projectId: string): Promise<void> {
    const state = this.getChatState(projectId);
    if (state.streaming) return;
    try {
      const thread = await getProjectChat(projectId);
      if (state.streaming) return;
      state.sessionId = thread.session_id;
      state.messages = thread.messages;
      state.streaming = thread.streaming;
      state.loaded = true;
      if (this.activeProjectId === projectId) {
        this.updateChatUI();
      }
    } catch (err) {
      this.log("warn", `Failed to load chat for ${projectId}: ${String(err)}`);
    }
  }

  private updateChatUI(): void {
    const project = this.activeProject();
    const state = project ? this.getChatState(project.id) : null;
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
    const projectId = this.activeProjectId;
    if (!projectId || !this.chatInfo.available) return;
    const state = this.getChatState(projectId);
    if (state.streaming) return;

    const prompt = this.chatInput.value.trim();
    if (!prompt) return;

    await this.flushAutoSave(false);

    this.chatInput.value = "";
    state.messages.push({ role: "user", text: prompt });
    state.streaming = true;
    state.activeRequestId = null;
    this.updateChatUI();

    try {
      const res = await sendProjectChat(projectId, {
        prompt,
        active_file: this.activeFilePath ?? undefined,
        active_mode: this.mode,
        model: this.chatModelSelect.value || undefined,
        session_id: state.sessionId,
      });
      state.activeRequestId = res.request_id;
    } catch (err) {
      state.streaming = false;
      state.activeRequestId = null;
      state.messages.push({ role: "error", text: String(err) });
      this.updateChatUI();
    }
  }

  private async handleChatStop(): Promise<void> {
    if (!this.activeProjectId) return;
    try {
      await stopProjectChat(this.activeProjectId);
    } catch (err) {
      this.log("error", `Failed to stop chat: ${String(err)}`);
    }
  }

  private async handleChatReset(): Promise<void> {
    const projectId = this.activeProjectId;
    if (!projectId) return;
    try {
      await resetProjectChat(projectId);
      const state = this.getChatState(projectId);
      state.sessionId = null;
      state.messages = [];
      state.streaming = false;
      state.activeRequestId = null;
      this.updateChatUI();
    } catch (err) {
      this.log("error", `Failed to reset chat: ${String(err)}`);
    }
  }

  private appendAssistantText(messages: ChatMessage[], text: string): void {
    if (!text) return;
    const last = messages[messages.length - 1];
    if (last && last.role === "assistant") {
      last.text += text;
    } else {
      messages.push({ role: "assistant", text });
    }
  }

  private handleServerEvent(ev: ServerEvent): void {
    switch (ev.kind) {
      case "chat": {
        const state = this.getChatState(ev.project);
        if (state.activeRequestId && state.activeRequestId !== ev.request_id) {
          return;
        }
        state.activeRequestId = ev.request_id;
        switch (ev.event.type) {
          case "session":
            state.sessionId = ev.event.session_id;
            break;
          case "text":
            this.appendAssistantText(state.messages, ev.event.text);
            break;
          case "tool":
            state.messages.push({
              role: "tool",
              text: `Tool: ${ev.event.name}`,
            });
            if (
              ev.event.name.endsWith("slicer_slice") ||
              ev.event.name.endsWith("slicer_send_to_plate")
            ) {
              if (ev.event.input?.target !== "headless") {
                this.pendingAutoSliceSync.set(
                  ev.project,
                  extractSlicerOverrides(ev.event.input)
                );
              }
            } else if (
              ev.event.name.endsWith("set_viewport") &&
              ev.project === this.activeProjectId
            ) {
              const mode = ev.event.input?.mode;
              if (mode === "design" || mode === "slice" || mode === "print") {
                this.setMode(mode);
              }
            }
            break;
          case "error":
            this.pendingAutoSliceSync.delete(ev.project);
            state.streaming = false;
            state.activeRequestId = null;
            state.messages.push({ role: "error", text: ev.event.message });
            break;
          case "finished": {
            state.streaming = false;
            state.activeRequestId = null;
            const pendingOverrides = this.pendingAutoSliceSync.get(ev.project);
            this.pendingAutoSliceSync.delete(ev.project);
            if (
              pendingOverrides !== undefined &&
              ev.project === this.activeProjectId &&
              this.health.pancake_configured
            ) {
              void this.handleSendToSlicer(pendingOverrides, true);
            }
            break;
          }
        }
        if (ev.project === this.activeProjectId) {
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
          ev.project === this.activeProjectId &&
          ev.path === this.activeFilePath &&
          ev.mtime_ms !== this.lastMtimeMs
        ) {
          void this.reloadActiveFileFromEvent(ev.project, ev.path);
        }
        break;
      }
      case "sync": {
        const proj = this.projects.find((p) => p.id === ev.project);
        if (proj) {
          proj.sync_status = ev.status;
          proj.sync_error = ev.message ?? null;
        }
        if (ev.project === this.activeProjectId) {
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
        this.slicerUrlByProject.set(ev.project, ev.slicer_url);
        if (ev.project === this.activeProjectId) {
          this.lastSentSourceByProject.set(ev.project, this.source);
          this.currentSlicerUrl = ev.slicer_url;
          this.sliceOpenTabLink.href = ev.slicer_url;
          this.slicerFrame.src = ev.slicer_url;
          this.updateSlicerStaleUI();
        }
        break;
      }
    }
  }

  private async reloadActiveFileFromEvent(
    projectId: string,
    filePath: string
  ): Promise<void> {
    try {
      const fresh = await readProjectFile(projectId, filePath);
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
        this.editor.setDocument(fresh.contents, languageForPath(filePath));
        this.updateHeaderState();
        this.updateSlicerStaleUI();
        if (isEditableCadFile(filePath)) {
          this.scheduleRender(0);
        }
        this.log("info", `Reloaded ${filePath} from workspace`);
      }
    } catch {
    }
  }

  private closeModal(): void {
    this.modalRoot.innerHTML = "";
    this.authModalOpen = false;
  }

  private showAuthModal(): void {
    this.authModalOpen = true;
    this.modalRoot.innerHTML = `
      <div class="modal-backdrop">
        <div class="modal-card">
          <div class="modal-header"><span>Sign In to OCAD Studio</span></div>
          <form id="auth-form">
            <div class="modal-body">
              <div class="modal-field">
                <label for="auth-token-input">Access token</label>
                <input type="password" id="auth-token-input" autocomplete="current-password" required />
              </div>
              <div class="modal-error hidden" id="auth-error"></div>
            </div>
            <div class="modal-footer">
              <button type="submit" class="primary">Sign In</button>
            </div>
          </form>
        </div>
      </div>
    `;
    const input = document.getElementById("auth-token-input") as HTMLInputElement;
    const errorEl = document.getElementById("auth-error")!;
    const form = document.getElementById("auth-form") as HTMLFormElement;
    input.focus();
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      void (async () => {
        errorEl.classList.add("hidden");
        try {
          await login(input.value.trim());
          this.closeModal();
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
    this.modalRoot.innerHTML = `
      <div class="modal-backdrop" id="modal-backdrop">
        <div class="modal-card">
          <div class="modal-header">
            <span>New Project</span>
            <button class="ghost" id="modal-close">×</button>
          </div>
          <form id="new-project-form">
            <div class="modal-body">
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
            </div>
            <div class="modal-footer">
              <button type="button" id="modal-cancel">Cancel</button>
              <button type="submit" class="primary">Create</button>
            </div>
          </form>
        </div>
      </div>
    `;
    const nameInput = document.getElementById("proj-name-input") as HTMLInputElement;
    const langSelect = document.getElementById("proj-lang-select") as HTMLSelectElement;
    const errorEl = document.getElementById("proj-error")!;
    nameInput.focus();
    document.getElementById("modal-close")!.addEventListener("click", () => this.closeModal());
    document.getElementById("modal-cancel")!.addEventListener("click", () => this.closeModal());
    document.getElementById("new-project-form")!.addEventListener("submit", (e) => {
      e.preventDefault();
      void (async () => {
        const name = nameInput.value.trim();
        if (!name) return;
        const language = langSelect.value as DocumentLanguage;
        const ext = language === "openscad" ? ".scad" : ".ocad";
        try {
          const created = await createProject({
            name,
            initial_file: `main${ext}`,
            language,
          });
          this.closeModal();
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
    const projectId = this.activeProjectId;
    if (!projectId) return;
    this.modalRoot.innerHTML = `
      <div class="modal-backdrop">
        <div class="modal-card">
          <div class="modal-header">
            <span>New File</span>
            <button class="ghost" id="modal-close">×</button>
          </div>
          <form id="new-file-form">
            <div class="modal-body">
              <div class="modal-field">
                <label for="file-name-input">File name</label>
                <input type="text" id="file-name-input" placeholder="part.ocad" required />
              </div>
              <div class="modal-error hidden" id="file-error"></div>
            </div>
            <div class="modal-footer">
              <button type="button" id="modal-cancel">Cancel</button>
              <button type="submit" class="primary">Create</button>
            </div>
          </form>
        </div>
      </div>
    `;
    const input = document.getElementById("file-name-input") as HTMLInputElement;
    const errorEl = document.getElementById("file-error")!;
    input.focus();
    document.getElementById("modal-close")!.addEventListener("click", () => this.closeModal());
    document.getElementById("modal-cancel")!.addEventListener("click", () => this.closeModal());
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
          await writeProjectFile(projectId, filename, initial, false);
          this.closeModal();
          await this.refreshProjects();
          await this.openFile(projectId, filename);
        } catch (err) {
          errorEl.textContent = String(err);
          errorEl.classList.remove("hidden");
        }
      })();
    });
  }

  private showRenameFileModal(projectId: string, currentPath: string): void {
    this.modalRoot.innerHTML = `
      <div class="modal-backdrop">
        <div class="modal-card">
          <div class="modal-header">
            <span>Rename File</span>
            <button class="ghost" id="modal-close">×</button>
          </div>
          <form id="rename-file-form">
            <div class="modal-body">
              <div class="modal-field">
                <label for="rename-input">New path</label>
                <input type="text" id="rename-input" required />
              </div>
              <div class="modal-error hidden" id="rename-error"></div>
            </div>
            <div class="modal-footer">
              <button type="button" id="modal-cancel">Cancel</button>
              <button type="submit" class="primary">Rename</button>
            </div>
          </form>
        </div>
      </div>
    `;
    const input = document.getElementById("rename-input") as HTMLInputElement;
    const errorEl = document.getElementById("rename-error")!;
    input.value = currentPath;
    input.focus();
    input.select();
    document.getElementById("modal-close")!.addEventListener("click", () => this.closeModal());
    document.getElementById("modal-cancel")!.addEventListener("click", () => this.closeModal());
    document.getElementById("rename-file-form")!.addEventListener("submit", (e) => {
      e.preventDefault();
      void (async () => {
        const nextPath = input.value.trim();
        if (!nextPath || nextPath === currentPath) {
          this.closeModal();
          return;
        }
        try {
          await renameProjectFile(projectId, currentPath, nextPath);
          this.closeModal();
          await this.refreshProjects();
          if (
            this.activeProjectId === projectId &&
            this.activeFilePath === currentPath
          ) {
            await this.openFile(projectId, nextPath);
          }
        } catch (err) {
          errorEl.textContent = String(err);
          errorEl.classList.remove("hidden");
        }
      })();
    });
  }

  private showConfirmDeleteFile(projectId: string, filePath: string): void {
    this.modalRoot.innerHTML = `
      <div class="modal-backdrop">
        <div class="modal-card">
          <div class="modal-header">
            <span>Delete File</span>
            <button class="ghost" id="modal-close">×</button>
          </div>
          <div class="modal-body">
            <div>Delete <strong>${escapeHtml(filePath)}</strong> from this project?</div>
          </div>
          <div class="modal-footer">
            <button type="button" id="modal-cancel">Cancel</button>
            <button type="button" id="modal-confirm" class="danger">Delete</button>
          </div>
        </div>
      </div>
    `;
    document.getElementById("modal-close")!.addEventListener("click", () => this.closeModal());
    document.getElementById("modal-cancel")!.addEventListener("click", () => this.closeModal());
    document.getElementById("modal-confirm")!.addEventListener("click", () => {
      void (async () => {
        try {
          await deleteProjectFile(projectId, filePath);
          this.closeModal();
          await this.refreshProjects();
          if (
            this.activeProjectId === projectId &&
            this.activeFilePath === filePath
          ) {
            const proj = this.activeProject();
            const next = pickInitialFile(proj?.files ?? []);
            if (next) {
              await this.openFile(projectId, next);
            } else {
              this.activeFilePath = null;
              this.source = "";
              this.savedSource = "";
              this.dirty = false;
              this.editor.setDocument("", "ocad");
              this.updateHeaderState();
            }
          }
        } catch (err) {
          this.closeModal();
          this.log("error", `Delete file failed: ${String(err)}`);
        }
      })();
    });
  }

  private showConfirmDeleteProject(project: ProjectSummary): void {
    this.modalRoot.innerHTML = `
      <div class="modal-backdrop">
        <div class="modal-card">
          <div class="modal-header">
            <span>Delete Project</span>
            <button class="ghost" id="modal-close">×</button>
          </div>
          <div class="modal-body">
            <div>Delete project <strong>${escapeHtml(project.name)}</strong> and all its files?</div>
          </div>
          <div class="modal-footer">
            <button type="button" id="modal-cancel">Cancel</button>
            <button type="button" id="modal-confirm" class="danger">Delete</button>
          </div>
        </div>
      </div>
    `;
    document.getElementById("modal-close")!.addEventListener("click", () => this.closeModal());
    document.getElementById("modal-cancel")!.addEventListener("click", () => this.closeModal());
    document.getElementById("modal-confirm")!.addEventListener("click", () => {
      void (async () => {
        try {
          await deleteProject(project.id);
          this.chatStateByProject.delete(project.id);
          this.closeModal();
          await this.refreshProjects();
          if (this.activeProjectId === project.id) {
            const next = this.projects[0] ?? null;
            if (next) {
              await this.selectProject(next.id, null);
            } else {
              this.activeProjectId = null;
              this.activeFilePath = null;
              this.source = "";
              this.savedSource = "";
              this.dirty = false;
              this.editor.setDocument("", "ocad");
              this.persistSelection();
              this.updateHeaderState();
              this.updateChatUI();
            }
          }
        } catch (err) {
          this.closeModal();
          this.log("error", `Delete project failed: ${String(err)}`);
        }
      })();
    });
  }

  private showManyfoldModal(): void {
    const project = this.activeProject();
    this.modalRoot.innerHTML = `
      <div class="modal-backdrop">
        <div class="modal-card wide">
          <div class="modal-header">
            <span>Manyfold Library &amp; Sync</span>
            <button class="ghost" id="modal-close">×</button>
          </div>
          <div class="modal-body">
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
          </div>
          <div class="modal-footer">
            <button type="button" id="modal-cancel">Close</button>
          </div>
        </div>
      </div>
    `;

    const listEl = document.getElementById("mf-list")!;
    const errorEl = document.getElementById("mf-error")!;
    const searchInput = document.getElementById("mf-search") as HTMLInputElement;

    document.getElementById("modal-close")!.addEventListener("click", () => this.closeModal());
    document.getElementById("modal-cancel")!.addEventListener("click", () => this.closeModal());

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
              const opened = await openManyfoldModel(m.id);
              this.closeModal();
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
        const models = await listManyfoldModels(q);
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
            await syncPull(project.id);
            await this.refreshProjects();
            if (this.activeFilePath) {
              await this.openFile(project.id, this.activeFilePath);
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
            await this.flushAutoSave(false);
            await syncPush(project.id);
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
