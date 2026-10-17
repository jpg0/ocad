#!/usr/bin/env python3
"""Measure the OpenSCAD corpus: import every Model, then render it.

`docs/openscad-corpus.md` reports how many corpus Models import and how many go
on to render, so the two counts need a repeatable way to be taken rather than a
one-off. This is that way: each Model is imported with `target/debug/scad-import`
and the request it produces is rendered through the OCCT backend by
`target/debug/kernel-host`, which is what the record describes.

    python3 tools/measure-corpus.py [CORPUS] [--timeout SECONDS]

CORPUS defaults to `~/Documents/OpenSCAD/projects`. Budget generously: the
slowest Model, `bulkhead-connector/bulkhead-connector-v2.scad`, renders in about
3m45s, and a pass that gives it less counts it as a failure and reports 51 render
rather than 52.

Build first, and build the Kernel with its OCCT backend last so that a later
plain `cargo build` does not replace it:

    cargo build -p scad-import
    CMAKE_POLICY_VERSION_MINIMUM=3.5 cargo build -p kernel-host --features occt-builtin
"""

import argparse
import json
import os
import subprocess
import sys
import tempfile

EXCLUDED_DIRECTORIES = {"backups", "_unsaved-backups"}

EXCLUDED_MODELS = {
    "gopro-mount/gopro_mounts_mooncactus.scad",
    "tap-button/tap_button.v1.scad",
}


def repository_root():
    return os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def corpus_models(root):
    found = []
    for directory, subdirectories, filenames in os.walk(root):
        subdirectories[:] = sorted(
            name for name in subdirectories if name not in EXCLUDED_DIRECTORIES
        )
        for filename in sorted(filenames):
            if not filename.endswith(".scad"):
                continue
            relative = os.path.relpath(os.path.join(directory, filename), root)
            if relative not in EXCLUDED_MODELS:
                found.append(relative)
    return sorted(found)


def import_model(importer, root, relative, timeout):
    path = os.path.join(root, relative)
    with open(path, "rb") as source:
        text = source.read()
    try:
        done = subprocess.run(
            [importer, "-", "--to", "json", "--diagnostics", "json",
             "--base-dir", os.path.dirname(path)],
            input=text, capture_output=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        return None, "importer timeout"
    if done.returncode != 0:
        return None, reason(done)
    return done.stdout, None


def render_model(kernel, request, stl, timeout):
    if os.path.exists(stl):
        os.remove(stl)
    try:
        done = subprocess.run([kernel, stl, "--backend", "occt"],
                              input=request, capture_output=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        return None, "kernel timeout"
    if done.returncode != 0:
        return None, reason(done)
    try:
        summary = json.loads(done.stdout.decode("utf8"))
    except ValueError:
        return None, "unreadable kernel summary"
    if not summary.get("ok") or not os.path.exists(stl):
        return None, str(summary)[:200]
    return summary, None


def reason(done):
    text = (done.stderr or done.stdout).decode("utf8", "replace").strip()
    return text.replace("\n", " ")[:200] or "exit %d" % done.returncode


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("corpus", nargs="?",
                        default=os.path.expanduser("~/Documents/OpenSCAD/projects"))
    parser.add_argument("--timeout", type=int, default=600,
                        help="seconds allowed per Model, per step (default 600)")
    options = parser.parse_args()

    root = repository_root()
    importer = os.path.join(root, "target/debug/scad-import")
    kernel = os.path.join(root, "target/debug/kernel-host")
    for binary in (importer, kernel):
        if not os.path.exists(binary):
            sys.exit("%s is not built; see this file's docstring" % binary)

    stl = os.path.join(tempfile.gettempdir(), "measure-corpus.stl")
    models = corpus_models(options.corpus)
    imported, rendered, failures = [], [], []

    for index, relative in enumerate(models, 1):
        request, why = import_model(importer, options.corpus, relative, options.timeout)
        if why is not None:
            failures.append((relative, "import: " + why))
            print("%3d/%d import  %-58s %s" % (index, len(models), relative, why),
                  flush=True)
            continue
        imported.append(relative)
        summary, why = render_model(kernel, request, stl, options.timeout)
        if why is not None:
            failures.append((relative, "render: " + why))
            print("%3d/%d import  %-58s render: %s" % (index, len(models), relative, why),
                  flush=True)
            continue
        rendered.append(relative)
        print("%3d/%d render  %-58s %6s triangles, %s" % (
            index, len(models), relative, summary.get("triangles"),
            summary.get("fidelity")), flush=True)

    print()
    print("import: %d of %d" % (len(imported), len(models)))
    print("render: %d of %d" % (len(rendered), len(models)))
    print()
    for relative, why in failures:
        print("  %-58s %s" % (relative, why))


if __name__ == "__main__":
    main()
