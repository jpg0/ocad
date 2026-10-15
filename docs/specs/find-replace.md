# Find and replace

The editor gets AppKit's find bar: find **and** replace over the active
document's buffer, in either language, wired through `NSTextView.usesFindBar`
and `performTextFinderAction:`.

## Why

A Model and an OpenSCAD script are both text that grows, and today there is no
way to search either one. Missing find is the kind of gap that makes someone keep
the file open in another editor. Replace is what makes the feature worth having:
renaming a module or a variable across a Model, or changing a set of literals, by
hand is slow and error-prone.

Both languages are edited in the same text view — a `Document` builds one
`EditorTextView` and one `NSScrollView` whatever its language
(`shell/Sources/OpenVCADShell/Documents.swift:21-44`) — so one wiring serves both
and nothing about searching depends on the language.

## Behaviour

### The bar

- Every editor text view is built with `usesFindBar = true`, beside the text
  view's existing configuration (`Documents.swift:26-40`). Find is AppKit's own
  find bar: the Shell owns no search UI and holds no search state.
- `usesFindBar` is a property of `NSTextView` (`AppKit/NSTextView.h:480`, macOS
  10.7+), and a find bar needs a container implementing
  `NSTextFinderBarContainer` (`AppKit/NSTextFinder.h:162-173`). Our text view
  already sits in an `NSScrollView` (`Documents.swift:21-44`), and `NSScrollView`
  conforms to that protocol (`AppKit/NSScrollView.h:25`), so the container
  requirement is already met and no extra view is added. This is why the feature
  is small: the editor is already the shape `NSTextFinder` wants — an
  `NSScrollView` wrapping the text view, no custom `NSTextStorage`, and
  highlighting that applies attributes only
  (`shell/Sources/OpenVCADShell/SyntaxHighlighting.swift:47-61`).
- `incrementalSearchingEnabled` is set to `true` explicitly, so the bar
  highlights matches as the query is typed. It is set rather than relied on,
  because AppKit's default is not documented (unverified).
- The bar is **per text view**, and each tab has its own text view
  (`Documents.swift:21-44`). Consequences when switching tabs: the query, the
  match list and whether the bar is open all belong to the document, so a tab
  switch neither carries the query across nor closes the other tab's bar; the bar
  is a subview of that document's scroll view, so it travels with the tab.
  Closing a tab discards its bar state with the rest of the document.
- Find searches the buffer as it stands — the unsaved text, not the file — and it
  searches the whole buffer regardless of scrolling. It never searches across
  documents or tabs.
- Find knows nothing about the language. It matches raw text, including comments
  and string literals; no lexer is consulted. Case-insensitivity and
  contains / starts-with / full-word / ends-with are the bar's own controls
  (`NSTextFinderMatchingType`, `NSTextFinder.h:44-49`).

### The Edit menu

Add a **Find** submenu to the Edit menu, after Select All and behind its own
separator (`shell/Sources/OpenVCADShell/AppDelegate.swift:305-317`). It follows
the submenu pattern already used for Open Recent (`AppDelegate.swift:288-293`)
and Kernel (`AppDelegate.swift:325-330`).

| item | `NSTextFinderAction` tag | key equivalent |
|---|---|---|
| Find… | `ShowFindInterface` (1) | ⌘F |
| Find and Replace… | `ShowReplaceInterface` (12) | ⌥⌘F |
| Find Next | `NextMatch` (2) | ⌘G |
| Find Previous | `PreviousMatch` (3) | ⇧⌘G |
| Use Selection for Find | `SetSearchString` (7) | ⌘E |

All five share the action `performTextFinderAction:` and are distinguished only
by their tag — this is exactly how AppKit documents the action
(`NSTextFinder.h:101-103`), and the tags are the values of the
`NSTextFinderAction` enum (`NSTextFinder.h:21-34`). `performTextFinderAction:` is
declared on `NSResponder` (`AppKit/NSResponder.h:368`), so these are responder
items with no target, matching how Undo/Redo/Cut/Copy/Paste/Delete/Select All are
built today (`AppDelegate.swift:307-315`) rather than the `commandItem` form used
for the Shell's own actions (`AppDelegate.swift:249-257`). The existing helper
`responderItem` (`AppDelegate.swift:259-266`) does not set a tag and must grow
one.

**Replace, Replace All and Replace and Find get no menu items.** They are driven
by the bar's own buttons, which is where AppKit puts them and where their
enabled state is already tracked: `NSTextFinder` never edits the buffer itself,
it asks the client to (`NSTextFinder.h:139-144`), so the bar and the client are
coupled already, and duplicating the actions in the menu would mean tracking the
bar's state in the menu's validation. Replace is reached by opening Find and
Replace… (⌥⌘F), the item whose tag shows the bar's replace row.

The items act on the first responder, like the rest of the Edit menu. The Shell
must make the active tab's text view first responder when a tab is activated (in
`activate`, `AppDelegate.swift:609-616`); otherwise ⌘F after a tab switch can
target the wrong text view or nothing. Whether `NSTabView` already moves focus to
the newly selected tab's text view is unverified. With the viewport focused the
Find items disable, exactly as Cut and Copy already do.

### Undo

Replace is **undoable**, and per document.

- The text view is an `EditorTextView` whose `undoManager` is a private
  per-document `UndoManager` (`Documents.swift:65-68`), and `allowsUndo` is true
  (`Documents.swift:28`). The Undo and Redo menu items are responder items
  (`AppDelegate.swift:307-308`), so they already route to the active text view's
  manager.
- `NSTextFinder` does not touch the text storage: it calls the client's
  `shouldReplaceCharactersInRanges:withStrings:`,
  `replaceCharactersInRange:withString:` and `didReplaceCharacters`
  (`NSTextFinder.h:142-144`). For `NSTextView` that is the text view's normal
  edit path, so a replacement is registered on `undoManager` — the document's
  own. Replace therefore undoes with ⌘Z and does not disturb another tab's undo
  stack.
- A **Replace All is a single undo step**: one ⌘Z restores the buffer as it was
  before the replace-all. That is the requirement; whether AppKit registers it as
  one group is unverified and is part of the runtime check below. If it turns out
  to be several, the Shell groups them — the text view's undo manager is ours, so
  grouping is available.

### Interaction with syntax highlighting

- `textDidChange` reapplies highlighting after every change
  (`AppDelegate.swift:532-534`), and `SyntaxHighlighting.apply` rewrites
  attributes over the whole buffer: `setAttributes(baseAttributes(), range:
  full)` and then one `addAttribute(.foregroundColor, …)` per token
  (`SyntaxHighlighting.swift:55-60`). Because highlighting sets only *storage*
  attributes — font and foreground colour, `SyntaxHighlighting.swift:31-33` — it
  cannot erase the bar's own feedback, which AppKit draws as temporary
  layout-manager attributes: selected-text attributes are temporary
  (`NSTextView.h:336`) and `showFindIndicatorForRange:` applies a temporary
  highlighting effect for a find result (`NSTextView.h:404`). A re-highlight
  therefore does not clear the matches, and the find bar does not fight the
  palette. **Unverified**: nobody has run this; it rests on the documented
  temporary-attribute behaviour.
- The reverse also holds. `apply` sets base attributes over the full range, which
  is how stale token colour is cleared today; the finder's highlights are not
  storage attributes, so they survive that.
- Match feedback is never part of the document: it is not written to the buffer,
  never saved, and never exported.

### Replace and the render

- Replace is an edit, so it takes the same path as typing: `textDidChange` marks
  the document edited (`AppDelegate.swift:531`) and, for the active document,
  restarts the 350 ms debounce (`AppDelegate.swift:535-539`) that leads to a
  render (`AppDelegate.swift:542-556`). **Yes, a replace re-renders, and it
  must** — the preview follows the buffer, and a replace that changed geometry
  while leaving the viewport stale would be wrong.
- The consequences are deliberate and named. A replace makes the document dirty
  (`isEdited`), so the tab shows its edited dot (`Documents.swift:55`), a close
  or quit prompts (`AppDelegate.swift:805-832`), and — per
  [`auto-reload.md`](auto-reload.md) — a document with unsaved edits is no longer
  reloaded from disk. Replacing text is the user taking ownership of the buffer.
- Typing in the *search field* is not an edit: the field belongs to the bar, not
  to the document text view, so it does not mark the document edited and does not
  trigger a render. Only a replace does. (Unverified at runtime; it follows from
  the bar being a separate view.)
- A replace that produces an identical buffer (replacing a match with the same
  string) still counts as an edit, because `textDidChange` fires and nothing
  compares the old and new text (`AppDelegate.swift:527-531`). Undoing back to
  the pre-replace text does not clear the edited flag either, because the flag is
  never recomputed (`Documents.swift:7`). Both are the existing behaviour of the
  edited flag, not new to replace.

### Edge cases

- No selection: `firstSelectedRange` falls back to the insertion point
  (`NSTextFinder.h:133`), which is what Use Selection for Find and Find Next
  need. AppKit handles it; the Shell does not special-case it.
- An empty query matches nothing and leaves Replace and Replace All inert.
- A replace with an empty replacement deletes the matches; that is a normal,
  undoable edit.
- A buffer that does not render — a Model that will not parse, a `.scad`
  construct the importer refuses (ADR-0014:26-29) — is irrelevant to find.
  Searching and replacing are textual and work on it; the render that follows
  reports the diagnostic as it does today (`AppDelegate.swift:580-584`).

## Where it lives

Entirely in `OpenVCADShell`: `Documents.swift` sets `usesFindBar` and
`incrementalSearchingEnabled` where the text view is built, and `AppDelegate`
adds the Find submenu.

**There is no `OpenVCADKit` logic, and that is deliberate.** ADR-0011's default is
Kit logic with thin AppKit wiring, but here the behaviour *is* AppKit's text
system operating on the live `NSTextView`. Re-implementing search over a
Foundation copy of the string in the Kit would be a second, divergent search over
a snapshot. The AppKit-free half of the Shell has nothing to say about this
feature.

## Not in this feature

- **A Shell-built find panel or find bar.** No search UI of our own, no highlight
  layer of our own, no search state in `AppDelegate`.
- **Replace, Replace All and Replace and Find menu items.** The bar's buttons
  drive them.
- **Find anywhere but the buffer.** Not in the viewport, not in the status bar,
  not in file names, not in triangle counts or degradations.
- **Cross-document or project-wide search.** No find in all tabs, no
  find-in-files.
- **Regular expressions.** The bar offers substring, word, prefix and suffix
  matching (`NSTextFinder.h:44-49`) and nothing more.
- **Lexer-aware search.** No "find symbol", no skipping comments or strings.
- **Persisting the query or the bar's open state** across launches or across
  tabs.
- **Highlighting all matches while the bar is closed.** Match feedback exists only
  while the bar is open.
- **Replacing inside a `.scad` `include`/`use` target.** Find only ever sees the
  open document's own text; included files are not documents (ADR-0014:26-28).

## Validation

There is no headless test, and this spec says so rather than inventing one. The
behaviour is `NSTextView` + `NSTextFinder` inside AppKit, and `OpenVCADKit` — the
half `swift test` can run — has no part in it (ADR-0011;
`shell/README.md:81-83`). No Kit file should change for this feature; a diff
appearing under `OpenVCADKit` is the signal that it was built in the wrong place.

What must exist instead:

1. **A runtime check before the work is called done.** The public SDK header does
   not list `NSTextFinderClient` among `NSTextView`'s declared conformances:
   `NSTextView.h:76` declares `NSTextView : NSText <NSColorChanging,
   NSMenuItemValidation, NSUserInterfaceValidations, NSTextInputClient,
   NSTextLayoutOrientationProvider, NSDraggingSource,
   NSStandardKeyBindingResponding, NSTextInput,
   NSAccessibilityNavigableStaticText, NSTextContent>` — and `NSTextFinderClient`
   is not among them, though `NSTextFinder` requires a client implementing that
   protocol (`NSTextFinder.h:58-59`, declared at `NSTextFinder.h:98`). The find
   bar's functioning therefore rests on an **undocumented conformance**, and
   **nobody has run this**. Verify at the screen that: ⌘F opens the bar in the
   focused document; typing a query
   highlights matches incrementally; ⌘G and ⇧⌘G move between matches; ⌘E sets the
   query from the selection; ⌥⌘F shows the replace row; Replace, Replace All and
   Replace and Find change the buffer; ⌘Z undoes a Replace and undoes a Replace
   All as **one** step; and a replace re-renders. If `NSTextView` turns out not to
   handle `performTextFinderAction:` itself — `NSResponder.h:368` only declares
   it, and `NSTextFinder.h:61-62` tells a responder to forward to
   `+[NSTextFinder performAction:forClient:]` — the wiring point is the
   `EditorTextView` subclass (`Documents.swift:65`), which forwards with itself
   as the client.
2. **A manual checklist at the screen**, because no test can: both `.ocad` and
   `.scad` search the same way; the bar is per tab (open it in two tabs, confirm
   the queries are independent, and that switching tabs does not move the bar);
   re-highlighting after an edit does not clear the matches; the Find items are
   enabled with the editor focused and disabled with the viewport focused;
   Replace All leaves the document edited (dot in the tab) and prompts on close.
