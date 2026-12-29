export type ToolBrand =
  | "ocad"
  | "slicer"
  | "printer"
  | "files"
  | "web"
  | "generic";

export interface ToolPresentation {
  brand: ToolBrand;
  app: string;
  task: string;
  detail?: string;
  rawName: string;
}

interface KnownTool {
  brand: ToolBrand;
  app: string;
  task: string;
}

const KNOWN_OCAD_TOOLS: Record<string, KnownTool> = {
  render: { brand: "ocad", app: "OCAD", task: "Render model" },
  view: { brand: "ocad", app: "OCAD", task: "Capture viewport" },
  silhouette: { brand: "ocad", app: "OCAD", task: "Inspect silhouette" },
  xsection: { brand: "ocad", app: "OCAD", task: "Inspect cross-section" },
  cross_section: { brand: "ocad", app: "OCAD", task: "Inspect cross-section" },
  x_section: { brand: "ocad", app: "OCAD", task: "Inspect cross-section" },
  section: { brand: "ocad", app: "OCAD", task: "Measure section" },
  meshcheck: { brand: "ocad", app: "OCAD", task: "Check mesh integrity" },
  leaktest: { brand: "ocad", app: "OCAD", task: "Run leak test" },
  geomdiff: { brand: "ocad", app: "OCAD", task: "Compare geometry" },
  verify: { brand: "ocad", app: "OCAD", task: "Verify model" },
  dsl_guide: { brand: "ocad", app: "OCAD", task: "Read DSL guide" },
  set_viewport: { brand: "ocad", app: "OCAD", task: "Switch viewport" },
  rename: { brand: "ocad", app: "OCAD", task: "Rename project" },
  list_projects: { brand: "ocad", app: "OCAD", task: "List projects" },
  read_project_file: { brand: "ocad", app: "OCAD", task: "Read project file" },
  read_chat: { brand: "ocad", app: "OCAD", task: "Read chat history" },
  search_chats: { brand: "ocad", app: "OCAD", task: "Search chat history" },
  request_feature: { brand: "ocad", app: "OCAD", task: "Log feature request" },
  slicer_status: { brand: "slicer", app: "Slicer", task: "Check slicer status" },
  slicer_project: { brand: "slicer", app: "Slicer", task: "Inspect slicer plate" },
  slicer_slice: { brand: "slicer", app: "Slicer", task: "Slice model" },
  slicer_inspect: { brand: "slicer", app: "Slicer", task: "Inspect slice" },
  slicer_render: { brand: "slicer", app: "Slicer", task: "Render slice preview" },
  slicer_send_to_plate: {
    brand: "slicer",
    app: "Slicer",
    task: "Send to build plate",
  },
  slicer_printers: {
    brand: "printer",
    app: "Printers",
    task: "Check printers",
  },
};

const KNOWN_PANCAKESLICER_TOOLS: Record<string, KnownTool> = {
  workspace: { brand: "slicer", app: "PancakeSlicer", task: "Manage workspace" },
  projects: { brand: "slicer", app: "PancakeSlicer", task: "Manage slicer projects" },
  list_profiles: { brand: "slicer", app: "PancakeSlicer", task: "List slicer profiles" },
  resolve_profiles: { brand: "slicer", app: "PancakeSlicer", task: "Resolve slicer profiles" },
  library: { brand: "slicer", app: "PancakeSlicer", task: "Manage library" },
  printer_ams: { brand: "printer", app: "Printers", task: "Inspect printer AMS" },
  fleet_overview: { brand: "printer", app: "Printers", task: "Check printer fleet" },
  list_printers: { brand: "printer", app: "Printers", task: "List printers" },
  printer_status: { brand: "printer", app: "Printers", task: "Check printer status" },
  printer_preflight: { brand: "printer", app: "Printers", task: "Run printer preflight" },
  printer_control: { brand: "printer", app: "Printers", task: "Control printer" },
  printer_device: { brand: "printer", app: "Printers", task: "Control printer device" },
  printer_macro: { brand: "printer", app: "Printers", task: "Run printer macro" },
  printer_skip_objects: { brand: "printer", app: "Printers", task: "Skip print objects" },
  printer_manage: { brand: "printer", app: "Printers", task: "Manage printers" },
  camera_snapshot: { brand: "printer", app: "Printers", task: "Capture camera snapshot" },
  printer_job_thumbnail: { brand: "printer", app: "Printers", task: "Fetch job thumbnail" },
  slice_model: { brand: "slicer", app: "PancakeSlicer", task: "Slice model" },
  get_job: { brand: "slicer", app: "PancakeSlicer", task: "Inspect slice job" },
  list_jobs: { brand: "slicer", app: "PancakeSlicer", task: "List slice jobs" },
  cancel_job: { brand: "slicer", app: "PancakeSlicer", task: "Cancel slice job" },
  slice_inspect: { brand: "slicer", app: "PancakeSlicer", task: "Inspect slice" },
  slice_compare: { brand: "slicer", app: "PancakeSlicer", task: "Compare slices" },
  slice_render: { brand: "slicer", app: "PancakeSlicer", task: "Render slice preview" },
  top_surfaces: { brand: "slicer", app: "PancakeSlicer", task: "Inspect top surfaces" },
  stress_inspect: { brand: "slicer", app: "PancakeSlicer", task: "Inspect print stress" },
  download_job: { brand: "slicer", app: "PancakeSlicer", task: "Download sliced file" },
  send_job: { brand: "printer", app: "Printers", task: "Send print job" },
  print_queue: { brand: "printer", app: "Printers", task: "Manage print queue" },
  reprints: { brand: "printer", app: "Printers", task: "Manage reprints" },
  settings: { brand: "slicer", app: "PancakeSlicer", task: "Manage slicer settings" },
  tokens: { brand: "slicer", app: "PancakeSlicer", task: "Manage API tokens" },
  status: { brand: "slicer", app: "PancakeSlicer", task: "Check slicer status" },
  api: { brand: "slicer", app: "PancakeSlicer", task: "Call slicer API" },
};

const KNOWN_BUILTIN_TOOLS: Record<string, KnownTool> = {
  Read: { brand: "files", app: "Files", task: "Read file" },
  Edit: { brand: "files", app: "Files", task: "Edit file" },
  Write: { brand: "files", app: "Files", task: "Write file" },
  Glob: { brand: "files", app: "Files", task: "Find files" },
  Grep: { brand: "files", app: "Files", task: "Search files" },
  WebSearch: { brand: "web", app: "Web", task: "Search the web" },
  WebFetch: { brand: "web", app: "Web", task: "Fetch web page" },
  Bash: { brand: "generic", app: "Shell", task: "Run command" },
};

const BRAND_ICONS: Record<ToolBrand, string> = {
  ocad: `<svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 1.75 13.5 4.9v6.2L8 14.25 2.5 11.1V4.9L8 1.75Z"/><path d="M2.5 4.9 8 8.05l5.5-3.15"/><path d="M8 8.05v6.2"/></svg>`,
  slicer: `<svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2 14 5.2 8 8.4 2 5.2 8 2Z"/><path d="M2 8.2 8 11.4l6-3.2"/><path d="M2 11.2 8 14.4l6-3.2"/></svg>`,
  printer: `<svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4.5 5.5V2.5h7v3"/><rect x="2.25" y="5.5" width="11.5" height="5.5" rx="1.5"/><path d="M4.5 9.5h7v4h-7v-4Z"/><circle cx="11.25" cy="7.75" r="0.6" fill="currentColor" stroke="none"/></svg>`,
  files: `<svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9.5 2H4.25A1.25 1.25 0 0 0 3 3.25v9.5A1.25 1.25 0 0 0 4.25 14h7.5A1.25 1.25 0 0 0 13 12.75V5.5L9.5 2Z"/><path d="M9.5 2v3.5H13"/></svg>`,
  web: `<svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="8" cy="8" r="5.75"/><path d="M2.5 8h11"/><path d="M8 2.25c1.6 1.55 2.4 3.55 2.4 5.75S9.6 12.2 8 13.75C6.4 12.2 5.6 10.2 5.6 8S6.4 3.8 8 2.25Z"/></svg>`,
  generic: `<svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10.4 3.1a3 3 0 0 0 2.5 4.2l.4-.1a3 3 0 0 1-4.1 2.7L4.7 14.1a1.1 1.1 0 0 1-1.6-1.6l4.2-4.5a3 3 0 0 1 2.7-4.1l.4-.8Z"/></svg>`,
};

function stripToolPrefix(text: string): string {
  return text.replace(/^Tool:\s*/i, "").trim();
}

function humanizeIdentifier(name: string): string {
  const spaced = name
    .replace(/([a-z0-9])([A-Z])/g, "$1 $2")
    .replace(/[_-]+/g, " ")
    .trim();
  if (!spaced) return "Run tool";
  return spaced.charAt(0).toUpperCase() + spaced.slice(1);
}

function formatServerName(server: string): string {
  const lower = server.toLowerCase();
  if (lower === "ocad") return "OCAD";
  if (lower === "pancakeslicer") return "PancakeSlicer";
  return humanizeIdentifier(server);
}

function readStringField(
  input: Record<string, unknown> | undefined,
  key: string
): string | undefined {
  const value = input?.[key];
  if (typeof value !== "string") return undefined;
  const trimmed = value.trim();
  return trimmed ? trimmed : undefined;
}

function describePrinterAction(action: string | undefined): string | undefined {
  switch (action?.toLowerCase()) {
    case "list":
      return "List printers";
    case "status":
      return "Check printer status";
    case "preflight":
      return "Run printer preflight";
    case "send":
      return "Send print job";
    case "control":
      return "Control printer";
    default:
      return undefined;
  }
}

function describeViewportMode(mode: string | undefined): string | undefined {
  switch (mode?.toLowerCase()) {
    case "design":
      return "Switch to Design view";
    case "slice":
      return "Switch to Slice view";
    case "print":
      return "Switch to Print view";
    default:
      return undefined;
  }
}

export function describeToolCall(
  text: string,
  toolName?: string,
  toolInput?: Record<string, unknown>
): ToolPresentation {
  const rawName = (toolName ?? stripToolPrefix(text)).trim();

  const mcpMatch = /^mcp__([^_]+)__(.+)$/.exec(rawName);
  const server = mcpMatch ? mcpMatch[1] : undefined;
  const shortName = mcpMatch ? mcpMatch[2] : rawName;

  if (!server || server === "ocad") {
    const knownOcad = KNOWN_OCAD_TOOLS[shortName];
    if (knownOcad) {
      let task = knownOcad.task;
      let detail: string | undefined;

      if (shortName === "set_viewport") {
        task =
          describeViewportMode(
            readStringField(toolInput, "mode") ??
              readStringField(toolInput, "tab")
          ) ?? task;
      } else if (shortName === "slicer_printers") {
        task =
          describePrinterAction(readStringField(toolInput, "action")) ?? task;
      } else if (
        shortName === "slicer_slice" ||
        shortName === "slicer_send_to_plate"
      ) {
        detail = readStringField(toolInput, "printer");
      }

      return {
        brand: knownOcad.brand,
        app: knownOcad.app,
        task,
        detail,
        rawName,
      };
    }
  }

  if (server === "pancakeslicer") {
    const knownSlicer = KNOWN_PANCAKESLICER_TOOLS[shortName];
    if (knownSlicer) {
      return {
        brand: knownSlicer.brand,
        app: knownSlicer.app,
        task: knownSlicer.task,
        rawName,
      };
    }
    return {
      brand: "slicer",
      app: "PancakeSlicer",
      task: humanizeIdentifier(shortName),
      rawName,
    };
  }

  const knownBuiltin = KNOWN_BUILTIN_TOOLS[rawName];
  if (knownBuiltin) {
    return {
      brand: knownBuiltin.brand,
      app: knownBuiltin.app,
      task: knownBuiltin.task,
      rawName,
    };
  }

  if (server) {
    return {
      brand: server === "ocad" ? "ocad" : "generic",
      app: formatServerName(server),
      task: humanizeIdentifier(shortName),
      rawName,
    };
  }

  return {
    brand: "generic",
    app: "Tool",
    task: humanizeIdentifier(rawName),
    rawName,
  };
}

export function renderToolMessage(info: ToolPresentation): DocumentFragment {
  const frag = document.createDocumentFragment();

  const icon = document.createElement("span");
  icon.className = `chat-tool-icon ${info.brand}`;
  icon.innerHTML = BRAND_ICONS[info.brand];

  const body = document.createElement("span");
  body.className = "chat-tool-body";

  const task = document.createElement("span");
  task.className = "chat-tool-task";
  task.textContent = info.task;
  body.appendChild(task);

  const metaText = info.detail ?? info.app;
  if (metaText) {
    const meta = document.createElement("span");
    meta.className = "chat-tool-meta";
    meta.textContent = metaText;
    body.appendChild(meta);
  }

  frag.append(icon, body);
  return frag;
}
