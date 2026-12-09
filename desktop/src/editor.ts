import {
  autocompletion,
  closeBrackets,
  closeBracketsKeymap,
} from "@codemirror/autocomplete";
import {
  defaultKeymap,
  history,
  historyKeymap,
  indentWithTab,
} from "@codemirror/commands";
import {
  bracketMatching,
  HighlightStyle,
  indentOnInput,
  StreamLanguage,
  syntaxHighlighting,
} from "@codemirror/language";
import { oCaml } from "@codemirror/legacy-modes/mode/mllike";
import { Diagnostic, lintGutter, setDiagnostics } from "@codemirror/lint";
import { searchKeymap, highlightSelectionMatches } from "@codemirror/search";
import { Compartment, EditorState } from "@codemirror/state";
import {
  EditorView,
  highlightActiveLine,
  highlightActiveLineGutter,
  keymap,
  lineNumbers,
} from "@codemirror/view";
import { tags } from "@lezer/highlight";
import type { DocumentLanguage, ScadDiagnostic } from "./types";

const scadKeywords = new Set([
  "module",
  "function",
  "if",
  "else",
  "for",
  "let",
  "each",
  "true",
  "false",
  "undef",
  "include",
  "use",
]);

const scadBuiltins = new Set([
  "cube",
  "sphere",
  "cylinder",
  "polyhedron",
  "circle",
  "square",
  "polygon",
  "text",
  "translate",
  "rotate",
  "scale",
  "mirror",
  "multmatrix",
  "color",
  "union",
  "difference",
  "intersection",
  "hull",
  "minkowski",
  "linear_extrude",
  "rotate_extrude",
  "offset",
  "projection",
  "import",
  "surface",
  "echo",
  "assert",
  "str",
  "len",
  "sin",
  "cos",
  "tan",
  "asin",
  "acos",
  "atan",
  "atan2",
  "abs",
  "min",
  "max",
  "sqrt",
  "pow",
  "floor",
  "ceil",
  "round",
  "PI",
]);

interface ScadState {
  inBlockComment: boolean;
}

const openScadLanguage = StreamLanguage.define<ScadState>({
  startState: () => ({ inBlockComment: false }),
  token(stream, state) {
    if (state.inBlockComment) {
      if (stream.match("*/")) {
        state.inBlockComment = false;
      } else {
        stream.next();
      }
      return "comment";
    }
    if (stream.eatSpace()) return null;
    if (stream.match("//")) {
      stream.skipToEnd();
      return "comment";
    }
    if (stream.match("/*")) {
      state.inBlockComment = true;
      return "comment";
    }
    if (stream.match('"')) {
      while (!stream.eol()) {
        const ch = stream.next();
        if (ch === "\\") {
          stream.next();
        } else if (ch === '"') {
          break;
        }
      }
      return "string";
    }
    if (stream.match(/^-?\d+(\.\d+)?([eE][+-]?\d+)?/)) {
      return "number";
    }
    if (stream.match(/^\$[a-zA-Z_][a-zA-Z0-9_]*/)) {
      return "variableName.special";
    }
    if (stream.match(/^[a-zA-Z_][a-zA-Z0-9_]*/)) {
      const word = stream.current();
      if (scadKeywords.has(word)) return "keyword";
      if (scadBuiltins.has(word)) return "variableName.standard";
      return "variableName";
    }
    if (stream.match(/^[+\-*/%=!<>&|^?:]+/)) {
      return "operator";
    }
    stream.next();
    return null;
  },
});

const ocamlLanguage = StreamLanguage.define(oCaml);

const darkTheme = EditorView.theme(
  {
    "&": {
      color: "#e2e8f0",
      backgroundColor: "#141820",
      height: "100%",
      fontSize: "13px",
      fontFamily:
        '"SF Mono", Menlo, Monaco, Consolas, "Liberation Mono", monospace',
    },
    ".cm-content": {
      caretColor: "#60a5fa",
      padding: "10px 0",
    },
    ".cm-cursor, .cm-dropCursor": {
      borderLeftColor: "#60a5fa",
    },
    "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection":
      {
        backgroundColor: "#264f78",
      },
    ".cm-activeLine": {
      backgroundColor: "rgba(255, 255, 255, 0.04)",
    },
    ".cm-gutters": {
      backgroundColor: "#11141b",
      color: "#64748b",
      border: "none",
      borderRight: "1px solid #1e2430",
    },
    ".cm-activeLineGutter": {
      backgroundColor: "rgba(255, 255, 255, 0.06)",
      color: "#cbd5e1",
    },
    ".cm-matchingBracket": {
      backgroundColor: "rgba(96, 165, 250, 0.25)",
      outline: "1px solid rgba(96, 165, 250, 0.5)",
    },
  },
  { dark: true }
);

const highlightStyle = HighlightStyle.define([
  { tag: tags.keyword, color: "#c084fc", fontWeight: "600" },
  { tag: tags.standard(tags.variableName), color: "#38bdf8" },
  { tag: tags.variableName, color: "#e2e8f0" },
  { tag: tags.special(tags.variableName), color: "#fbbf24" },
  { tag: tags.string, color: "#86efac" },
  { tag: tags.number, color: "#fda4af" },
  { tag: tags.comment, color: "#64748b", fontStyle: "italic" },
  { tag: tags.operator, color: "#94a3b8" },
  { tag: tags.typeName, color: "#fbbf24" },
  { tag: tags.atom, color: "#f472b6" },
]);

export class CodeEditor {
  private view: EditorView;
  private languageCompartment = new Compartment();
  private suppressChange = false;

  constructor(
    container: HTMLElement,
    initialSource: string,
    language: DocumentLanguage,
    onChange: (source: string) => void
  ) {
    const state = EditorState.create({
      doc: initialSource,
      extensions: [
        lineNumbers(),
        highlightActiveLineGutter(),
        highlightActiveLine(),
        history(),
        indentOnInput(),
        bracketMatching(),
        closeBrackets(),
        autocompletion(),
        highlightSelectionMatches(),
        lintGutter(),
        darkTheme,
        syntaxHighlighting(highlightStyle),
        this.languageCompartment.of(this.languageExtension(language)),
        keymap.of([
          ...closeBracketsKeymap,
          ...defaultKeymap,
          ...searchKeymap,
          ...historyKeymap,
          indentWithTab,
        ]),
        EditorView.updateListener.of((update) => {
          if (update.docChanged && !this.suppressChange) {
            onChange(update.state.doc.toString());
          }
        }),
      ],
    });

    this.view = new EditorView({
      state,
      parent: container,
    });
  }

  private languageExtension(language: DocumentLanguage) {
    return language === "openscad" ? openScadLanguage : ocamlLanguage;
  }

  setDocument(source: string, language: DocumentLanguage): void {
    this.suppressChange = true;
    try {
      this.view.dispatch({
        changes: {
          from: 0,
          to: this.view.state.doc.length,
          insert: source,
        },
        effects: this.languageCompartment.reconfigure(
          this.languageExtension(language)
        ),
      });
    } finally {
      this.suppressChange = false;
    }
  }

  setLanguage(language: DocumentLanguage): void {
    this.view.dispatch({
      effects: this.languageCompartment.reconfigure(
        this.languageExtension(language)
      ),
    });
  }

  getValue(): string {
    return this.view.state.doc.toString();
  }

  setDiagnostics(items: ScadDiagnostic[]): void {
    const doc = this.view.state.doc;
    const mapped: Diagnostic[] = [];
    for (const item of items) {
      if (!item.position) continue;
      const lineNumber = Math.max(1, Math.min(item.position.line, doc.lines));
      const line = doc.line(lineNumber);
      const col = Math.max(0, Math.min(item.position.col - 1, line.length));
      const from = line.from + col;
      const to = Math.min(line.to, Math.max(from + 1, from + 1));
      mapped.push({
        from,
        to,
        severity: item.kind === "error" ? "error" : "warning",
        message: item.message,
      });
    }
    this.view.dispatch(setDiagnostics(this.view.state, mapped));
  }

  clearDiagnostics(): void {
    this.view.dispatch(setDiagnostics(this.view.state, []));
  }

  focus(): void {
    this.view.focus();
  }

  destroy(): void {
    this.view.destroy();
  }
}
