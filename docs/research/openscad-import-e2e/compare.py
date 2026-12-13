#!/usr/bin/env python3
"""End-to-end comparison harness for the OpenSCAD importer and the DSL.

For each `.scad`:

  reference   OpenSCAD  ->  ref.stl
  tree path   scad-import in.scad out.stl                     (Geometry tree)
  dsl path    scad-import in.scad model.ml
              engine <libdir> model.ml | kernel-host dsl.stl  (Modelling DSL)

Then compare volumes / bounding boxes / centroids, and report.
"""
import json
import os
import subprocess
import sys

import stlutil as s

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..", ".."))
OPENSCAD = "/Applications/OpenSCAD-2021.01.app/Contents/MacOS/OpenSCAD"
SCAD_IMPORT = f"{ROOT}/target/debug/scad-import"
KERNEL_HOST = f"{ROOT}/target/debug/kernel-host"
ENGINE = f"{ROOT}/engine/_build/default/bin/engine.bc"
LIBDIR = f"{ROOT}/engine/_build/default/lib"

WORK = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(WORK, "out")

# Our kernel tessellates curved surfaces at segments_for(deg); deg=15 -> 24.
TESS = 24
FN_DEF = f"$fn={TESS}"


def run(cmd, timeout=120, stdin=None):
    try:
        p = subprocess.run(
            cmd,
            capture_output=True,
            text=True,
            timeout=timeout,
            input=stdin,
            cwd=OUT,
        )
        return p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired:
        return 124, "", "timeout"


def short(x):
    return " ".join(x.strip().splitlines()[-1:])[:200] if x.strip() else ""


def simplify(path):
    try:
        d = s.summary(path)
    except Exception as e:  # noqa: BLE001
        return {"error": str(e)}
    return d


def rel(a, b):
    if a == 0 and b == 0:
        return 0.0
    return abs(a - b) / max(abs(a), abs(b), 1e-9)


def bbox_delta(a, b):
    if not a or not b:
        return None
    return max(
        max(abs(a[0][i] - b[0][i]), abs(a[1][i] - b[1][i])) for i in range(3)
    )


def main():
    files = [os.path.abspath(p) for p in sys.argv[1:]]
    os.makedirs(OUT, exist_ok=True)
    results = []
    for path in files:
        name = os.path.relpath(path, os.path.join(WORK, "scad"))
        tag = name.replace("/", "__").replace(".scad", "")
        rec = {"file": name}

        ref = os.path.join(OUT, f"{tag}.ref.stl")
        rc, out, err = run([OPENSCAD, "-D", FN_DEF, "-o", ref, path], timeout=300)
        rec["ref_ok"] = rc == 0 and os.path.exists(ref)
        if not rec["ref_ok"]:
            rec["ref_err"] = short(err) or short(out)
            results.append(rec)
            print(json.dumps(rec))
            continue
        rec["ref"] = simplify(ref)

        # --- tree path -------------------------------------------------
        tree = os.path.join(OUT, f"{tag}.tree.stl")
        if os.path.exists(tree):
            os.remove(tree)
        rc, out, err = run([SCAD_IMPORT, path, tree], timeout=45)
        rec["tree_ok"] = rc == 0 and os.path.exists(tree)
        rec["tree_msg"] = short(err)
        if rec["tree_ok"]:
            rec["tree"] = simplify(tree)

        # --- dsl path --------------------------------------------------
        ml = os.path.join(OUT, f"{tag}.ml")
        rc, out, err = run([SCAD_IMPORT, path, ml])
        rec["ml_ok"] = rc == 0 and os.path.exists(ml)
        if rec["ml_ok"]:
            rec["ml_msg"] = short(err)
            rc, req, err = run([ENGINE, LIBDIR, ml], timeout=45)
            rec["engine_ok"] = rc == 0
            rec["engine_msg"] = short(err)
            if rec["engine_ok"]:
                dsl = os.path.join(OUT, f"{tag}.dsl.stl")
                if os.path.exists(dsl):
                    os.remove(dsl)
                rc, out, err = run([KERNEL_HOST, dsl], stdin=req, timeout=45)
                rec["dsl_ok"] = rc == 0 and os.path.exists(dsl)
                rec["dsl_msg"] = short(err)
                if rec["dsl_ok"]:
                    rec["dsl"] = simplify(dsl)
                    try:
                        rec["fidelity"] = json.loads(out)
                    except Exception:  # noqa: BLE001
                        pass
        else:
            rec["ml_msg"] = short(err)

        # --- comparisons ----------------------------------------------
        if rec.get("tree_ok") and rec["ref_ok"]:
            rec["tree_vol_rel"] = rel(rec["tree"]["volume"], rec["ref"]["volume"])
            rec["tree_bbox_delta"] = bbox_delta(
                (rec["tree"]["bounds_min"], rec["tree"]["bounds_max"]),
                (rec["ref"]["bounds_min"], rec["ref"]["bounds_max"]),
            )
        if rec.get("dsl_ok") and rec.get("tree_ok"):
            rec["dsl_vol_rel"] = rel(rec["dsl"]["volume"], rec["tree"]["volume"])
            rec["dsl_bbox_delta"] = bbox_delta(
                (rec["dsl"]["bounds_min"], rec["dsl"]["bounds_max"]),
                (rec["tree"]["bounds_min"], rec["tree"]["bounds_max"]),
            )
        if rec.get("dsl_ok") and rec["ref_ok"]:
            rec["dsl_ref_vol_rel"] = rel(rec["dsl"]["volume"], rec["ref"]["volume"])

        results.append(rec)
        print(json.dumps(rec))

    with open(os.path.join(OUT, "results.json"), "w") as f:
        json.dump(results, f, indent=1)


if __name__ == "__main__":
    main()
