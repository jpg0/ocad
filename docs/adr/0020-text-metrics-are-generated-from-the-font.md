# The Engine's font metrics are generated from the bundled font and checked in

The Engine lays text out — the `Translate` that centres it, the box an `Anchor`
places — but it cannot open a font: `engine/lib/dune` declares no libraries, and a
TTF parser in OCaml would be a second implementation of arithmetic the Kernel
already has. It cannot ask the Kernel either: that would put a round trip inside
flattening and make a Model's placement depend on a running Kernel, which ADR-0007
forbids. So the numbers are generated once, by a `kernel-host` binary
(`crates/kernel-host/src/bin/gen_text_metrics.rs`, `required-features = ["occt"]`)
that drives the very bridge the Kernel renders through — `StdPrs_BRepFont` at the
`ppem = 4800` configuration OCCT hard-codes, where FreeType's 26.6 advances and
outline boxes are exact, so `units / 64 × size / 4800` reproduces the Kernel's pen
positions instead of approximating them — and the module it prints is checked in as
`engine/lib/text_metrics.ml`. A Rust test regenerates the table and compares it with
the file byte for byte, so the checked-in numbers cannot drift from the font the
Kernel compiled in; generating it at *build* time is deliberately not done, because
dune would then depend on a cargo artifact and invert the build order the Engine
already imposes. Rejected: a hand-written table (drifts from the font, silently), an
OCaml TTF parser (a second implementation and a new dependency), and asking the
Kernel (placement depending on a process the Engine only brokers to). The table
covers U+0020 to U+00FF, and the Engine refuses a codepoint outside it by name,
because the Kernel would otherwise draw the font's `.notdef` box.
