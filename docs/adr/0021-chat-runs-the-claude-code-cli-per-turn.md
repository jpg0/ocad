# The chat pane runs the Claude Code CLI, one process per turn

**Amendment (2026-12-13).** The Swift Shell this describes is removed (ADR-0022). The Tauri app implements the same design in `desktop/src-tauri/src/chat.rs`: one `claude -p` process per turn, the same flags and allowed tools, and the `ocad-mcp` server started inline.

The window's `TabStrip` sits at the top above the toolbar, so switching the left
pane between the code editor and the chat with Claude (the toolbar's Code | Chat
control, View ▸ Show Chat ⌘⇧C) keeps the model tabs visible. The chat has to run
on the user's own Claude subscription, edit the Model the user is looking at, and
check its work with the same tools an agent outside the app would use.

We had three ways to reach Claude: the Messages API with an API key, the Claude
Agent SDK in a TypeScript or Python sidecar, or the `claude` CLI itself. The API
is billed per token rather than on the subscription, and leaves us writing the
tool loop. The SDK drives the same CLI underneath and would add a runtime to the
bundle. So the Shell runs the user's installed `claude`, found through
`OPENVCAD_CLAUDE`, then `~/.local/bin`, `~/.claude/local`, Homebrew and `PATH`,
and the bundle does not ship it.

Each message is one `claude -p --output-format stream-json --verbose` process
with the prompt on stdin, and `--resume <session id>` once a session exists, so
the Shell holds no long-lived process. The working directory is the document's
folder. Each document owns its own transcript and `ClaudeSession`, with its
session id kept in `UserDefaults` under `openvcad.chatSession.<path>` (the
standardized file path) so switching tabs isolates conversations per model and a
relaunch continues each model's chat. New Chat forgets only that document's
session.

What Claude may do is fixed by flags, not by a prompt UI:
`--permission-mode dontAsk --allowedTools "Read,Edit,Write,Glob,Grep,WebSearch,WebFetch,mcp__openvcad__*"`
with `--strict-mcp-config` and an inline `--mcp-config` that starts the
`openvcad-mcp` server against the Shell's own Engine. Every other tool, Bash
included, is refused without asking. Web search and fetch are allowed so Claude
can look up part dimensions, datasheets and OpenSCAD library docs. The cost is
that text from the web reaches a session that can edit files. The other limits
still hold: no Bash, and edits that land in the open document show up in the
editor straight away.

Claude changes the document by editing the file on disk, and the Shell's
auto-reload brings the change into the editor and re-renders it. To keep that
safe, Send is disabled while the active tab is untitled or has unsaved edits, so
Claude always reads what the user sees and its edits never collide with a dirty
buffer.

## Consequences

- No new runtime in the bundle. `bundle.sh` adds `openvcad-mcp` beside the Kernel.
- Each turn pays the CLI's start-up, a second or two, in exchange for no process
  lifecycle to manage. Stop interrupts that turn's process.
- The user's own Claude Code configuration (hooks, plugins, `CLAUDE.md`) applies
  to the chat, because it is their harness.
- The transcript shown in the pane is not restored on relaunch. Claude remembers
  the conversation, but the pane starts empty with a note that it is continuing.
- This uses the subscription for the user's own use. Shipping the app to others
  so it runs on *their* subscription is a policy question this ADR does not settle.
