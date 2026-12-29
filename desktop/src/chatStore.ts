import type {
  ChatEvent,
  ChatMessage,
  ChatThread,
  StudioMode,
} from "./types";

export interface SlicerOverrides {
  printer?: string;
  process?: string;
  settings?: Record<string, unknown>;
}

export interface SlicerRefreshRequest {
  pancakeProjectId?: string;
  autoSlice: boolean;
}

function extractPancakeProjectId(
  input?: Record<string, unknown>
): string | undefined {
  if (!input) return undefined;
  const candidate = input.pancake_project_id ?? input.project_id;
  if (typeof candidate === "string" && candidate.trim()) {
    return candidate.trim();
  }
  return undefined;
}

export interface ProjectChatState {
  sessionId: string | null;
  messages: ChatMessage[];
  streaming: boolean;
  activeRequestId: string | null;
  loaded: boolean;
}

export type ChatEffect =
  | { type: "setMode"; mode: StudioMode }
  | { type: "queueSlicerRefresh"; projectId: string; request: SlicerRefreshRequest }
  | { type: "clearSlicerRefresh"; projectId: string }
  | { type: "triggerSlicerRefresh"; projectId: string };

export interface ChatReduceResult {
  state: ProjectChatState;
  effects: ChatEffect[];
  ignored: boolean;
}

export function createEmptyChatState(): ProjectChatState {
  return {
    sessionId: null,
    messages: [],
    streaming: false,
    activeRequestId: null,
    loaded: false,
  };
}

function appendAssistantText(
  messages: ChatMessage[],
  text: string
): ChatMessage[] {
  if (!text) return messages;
  const last = messages[messages.length - 1];
  if (last && last.role === "assistant") {
    return [...messages.slice(0, -1), { ...last, text: last.text + text }];
  }
  return [...messages, { role: "assistant", text }];
}

export function reduceChatEvent(
  state: ProjectChatState,
  requestId: string,
  event: ChatEvent,
  projectId: string
): ChatReduceResult {
  if (state.activeRequestId && state.activeRequestId !== requestId) {
    return { state, effects: [], ignored: true };
  }

  const next: ProjectChatState = {
    ...state,
    activeRequestId: requestId,
    messages: state.messages,
  };
  const effects: ChatEffect[] = [];

  switch (event.type) {
    case "session":
      next.sessionId = event.session_id;
      break;
    case "text":
      next.messages = appendAssistantText(state.messages, event.text);
      break;
    case "tool":
      next.messages = [
        ...state.messages,
        {
          role: "tool",
          text: `Tool: ${event.name}`,
          toolName: event.name,
          toolInput: event.input,
        },
      ];
      if (
        event.name.endsWith("slicer_slice") ||
        event.name.endsWith("slicer_send_to_plate")
      ) {
        if (event.input?.target !== "headless") {
          effects.push({
            type: "queueSlicerRefresh",
            projectId,
            request: {
              pancakeProjectId: extractPancakeProjectId(event.input),
              autoSlice: event.name.endsWith("slicer_slice"),
            },
          });
        }
      } else if (
        event.name.endsWith("__slice_model") ||
        (event.name.endsWith("__workspace") && event.input?.action === "slice")
      ) {
        effects.push({
          type: "queueSlicerRefresh",
          projectId,
          request: {
            pancakeProjectId: extractPancakeProjectId(event.input),
            autoSlice: true,
          },
        });
      } else if (event.name.endsWith("set_viewport")) {
        const mode = event.input?.mode;
        if (mode === "design" || mode === "slice" || mode === "print") {
          effects.push({ type: "setMode", mode });
        }
      }
      break;
    case "error":
      next.streaming = false;
      next.activeRequestId = null;
      next.messages = [
        ...state.messages,
        { role: "error", text: event.message },
      ];
      effects.push({ type: "clearSlicerRefresh", projectId });
      break;
    case "finished":
      next.streaming = false;
      next.activeRequestId = null;
      effects.push({ type: "triggerSlicerRefresh", projectId });
      break;
  }

  return { state: next, effects, ignored: false };
}

export class ChatStore {
  private states = new Map<string, ProjectChatState>();

  get(projectId: string): ProjectChatState {
    let state = this.states.get(projectId);
    if (!state) {
      state = createEmptyChatState();
      this.states.set(projectId, state);
    }
    return state;
  }

  delete(projectId: string): void {
    this.states.delete(projectId);
  }

  setLoaded(projectId: string, thread: ChatThread): ProjectChatState {
    const current = this.get(projectId);
    if (current.streaming) return current;
    const next: ProjectChatState = {
      sessionId: thread.session_id,
      messages: [...thread.messages],
      streaming: thread.streaming,
      activeRequestId: current.activeRequestId,
      loaded: true,
    };
    this.states.set(projectId, next);
    return next;
  }

  beginSend(projectId: string, prompt: string): ProjectChatState {
    const current = this.get(projectId);
    const next: ProjectChatState = {
      ...current,
      messages: [...current.messages, { role: "user", text: prompt }],
      streaming: true,
      activeRequestId: null,
    };
    this.states.set(projectId, next);
    return next;
  }

  setRequestId(projectId: string, requestId: string): ProjectChatState {
    const current = this.get(projectId);
    const next: ProjectChatState = { ...current, activeRequestId: requestId };
    this.states.set(projectId, next);
    return next;
  }

  failSend(projectId: string, errorText: string): ProjectChatState {
    const current = this.get(projectId);
    const next: ProjectChatState = {
      ...current,
      messages: [...current.messages, { role: "error", text: errorText }],
      streaming: false,
      activeRequestId: null,
    };
    this.states.set(projectId, next);
    return next;
  }

  reset(projectId: string): ProjectChatState {
    const next = createEmptyChatState();
    this.states.set(projectId, next);
    return next;
  }

  applyEvent(
    projectId: string,
    requestId: string,
    event: ChatEvent
  ): ChatReduceResult {
    const current = this.get(projectId);
    const result = reduceChatEvent(current, requestId, event, projectId);
    if (!result.ignored) {
      this.states.set(projectId, result.state);
    }
    return result;
  }
}
