#!/usr/bin/env python3
"""Second phase: geometric diff of our renders against OpenSCAD's, per file,
using the user's geomdiff.py (OpenSCAD booleans on the exported STLs)."""
import json
import os
import re
import subprocess
import sys

WORK = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(WORK, "out")
TOOLS = "/Users/jpg/Documents/OpenSCAD/tools"
OPENSCAD = "/Applications/OpenSCAD-2021.01.app/Contents/MacOS/OpenSCAD"

summary_re = re.compile(
    r"^(in .*? but not .*?): ([\d.]+) mm3 of material in (\d+) lumps?(, plus (\d+) open shells)?"
)


def gdiff(a, b, timeout=600):
    env = dict(os.environ, OPENSCAD_BIN=OPENSCAD)
    try:
        p = subprocess.run(
            ["uv", "run", "geomdiff.py", a, b],
            capture_output=True, text=True, timeout=timeout, cwd=TOOLS, env=env,
        )
    except subprocess.TimeoutExpired:
        return {"error": "timeout"}
    res = {"rc": p.returncode}
    for line in p.stdout.splitlines():
        m = summary_re.match(line)
        if m:
            res[m.group(1)] = {
                "volume": float(m.group(2)),
                "lumps": int(m.group(3)),
                "open_shells": int(m.group(5) or 0),
            }
    if p.returncode != 0:
        res["stderr"] = p.stderr.strip().splitlines()[-1:] 
    return res


def main():
    results = json.load(open(os.path.join(OUT, "results.json")))
    for r in results:
        tag = r["file"].replace("/", "__").replace(".scad", "")
        ref = os.path.join(OUT, f"{tag}.ref.stl")
        tree = os.path.join(OUT, f"{tag}.tree.stl")
        dsl = os.path.join(OUT, f"{tag}.dsl.stl")
        if r.get("tree_ok") and os.path.exists(ref):
            r["gdiff_ref_tree"] = gdiff(ref, tree)
            print(r["file"], "ref|tree", r["gdiff_ref_tree"], flush=True)
        if r.get("dsl_ok") and os.path.exists(ref):
            r["gdiff_ref_dsl"] = gdiff(ref, dsl)
            print(r["file"], "ref|dsl", r["gdiff_ref_dsl"], flush=True)
        if r.get("tree_ok") and r.get("dsl_ok"):
            r["gdiff_tree_dsl"] = gdiff(tree, dsl)
            print(r["file"], "tree|dsl", r["gdiff_tree_dsl"], flush=True)
    json.dump(results, open(os.path.join(OUT, "results2.json"), "w"), indent=1)


if __name__ == "__main__":
    main()
