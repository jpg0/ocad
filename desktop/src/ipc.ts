import { invoke } from "@tauri-apps/api/core";
import type {
  ChatEvent,
  ChatHarnessInfo,
  ChatThread,
  DecodedRender,
  DocumentLanguage,
  ExportResult,
  RenderMeta,
} from "./types";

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

export async function renderModel(params: {
  source: string;
  language: DocumentLanguage;
  filePath: string | null;
  tessellationDeg: number;
  deadlineMs?: number;
}): Promise<DecodedRender> {
  const buffer = await invoke<ArrayBuffer>("render_model", {
    source: params.source,
    language: params.language,
    filePath: params.filePath,
    tessellationDeg: params.tessellationDeg,
    deadlineMs: params.deadlineMs ?? 2000,
  });
  return decodeMeshFrame(buffer);
}

export async function exportStl(params: {
  source: string;
  language: DocumentLanguage;
  filePath: string | null;
  outPath: string;
}): Promise<ExportResult> {
  return invoke<ExportResult>("export_stl", params);
}

export async function exportStep(params: {
  source: string;
  language: DocumentLanguage;
  filePath: string | null;
  outPath: string;
}): Promise<ExportResult> {
  return invoke<ExportResult>("export_step", params);
}

export async function convertScadToOcad(params: {
  source: string;
  filePath: string | null;
}): Promise<string> {
  return invoke<string>("convert_scad_to_ocad", params);
}

export async function readDocument(path: string): Promise<string> {
  return invoke<string>("read_document", { path });
}

export async function writeDocument(
  path: string,
  contents: string
): Promise<void> {
  return invoke<void>("write_document", { path, contents });
}

export async function checkFileMtime(path: string): Promise<number | null> {
  return invoke<number | null>("check_file_mtime", { path });
}

export async function getRecentFiles(): Promise<string[]> {
  return invoke<string[]>("get_recent_files");
}

export async function recordRecentFile(path: string): Promise<void> {
  return invoke<void>("record_recent_file", { path });
}

export async function openInOrcaSlicer(params: {
  source: string;
  language: DocumentLanguage;
  filePath: string | null;
  documentName: string;
}): Promise<string> {
  return invoke<string>("open_in_orcaslicer", params);
}

export async function getChatHarnesses(): Promise<ChatHarnessInfo[]> {
  return invoke<ChatHarnessInfo[]>("get_chat_harnesses");
}

export async function loadChatThread(
  filePath: string,
  harnessId: string
): Promise<ChatThread | null> {
  return invoke<ChatThread | null>("load_chat_thread", {
    filePath,
    harnessId,
  });
}

export async function sendChatMessage(params: {
  prompt: string;
  filePath: string;
  harnessId: string;
  model: string;
  sessionId: string | null;
}): Promise<void> {
  return invoke<void>("send_chat_message", params);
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
