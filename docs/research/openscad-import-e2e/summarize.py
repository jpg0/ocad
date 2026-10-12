#!/usr/bin/env python3
"""Summarize results2.json into a human table + findings."""
import json
import os

WORK = os.path.dirname(os.path.abspath(__file__))
R = json.load(open(os.path.join(WORK, "out", "results2.json")))

def fmt(x, nd=3):
    return "-" if x is None else f"{x:.{nd}f}"

print("=" * 100)
print("SUPPORTED FILES (importer accepted) — numeric agreement")
print("=" * 100)
hdr = f"{'file':34s} {'tris ref/tree/dsl':>20s} {'vol% tree':>9s} {'vol% dsl':>8s} {'bbox Δ':>7s}"
print(hdr)
for r in R:
    if not r.get("tree_ok") and not r.get("dsl_ok"):
        continue
    ref = r.get("ref", {})
    tree = r.get("tree", {})
    dsl = r.get("dsl", {})
    tris = f"{ref.get('triangles','-')}/{tree.get('triangles','-')}/{dsl.get('triangles','-')}"
    tv = r.get("tree_vol_rel")
    dv = r.get("dsl_ref_vol_rel")
    bb = r.get("tree_bbox_delta")
    print(f"{r['file']:34s} {tris:>20s} {fmt(tv*100 if tv is not None else None):>9s} "
          f"{fmt(dv*100 if dv is not None else None):>8s} {fmt(bb):>7s}")

print()
print("=" * 100)
print("TREE vs DSL (must be identical: same kernel, same tree)")
print("=" * 100)
for r in R:
    if r.get("tree_ok") and r.get("dsl_ok"):
        dv = r.get("dsl_vol_rel")
        bd = r.get("dsl_bbox_delta")
        flag = "" if (dv is None or dv < 1e-9) and (bd == 0) else "  <-- MISMATCH"
        print(f"{r['file']:34s} vol% {fmt(dv*100 if dv is not None else None, 6):>10s}  bboxΔ {fmt(bd,6):>9s}{flag}")

print()
print("=" * 100)
print("REFUSED FILES (expected: unsupported constructs named)")
print("=" * 100)
for r in R:
    if not r.get("tree_ok"):
        print(f"{r['file']:34s} {r.get('tree_msg','')[:90]}")

print()
print("=" * 100)
print("OPENSCAD ITSELF FAILED (no reference)")
print("=" * 100)
for r in R:
    if not r.get("ref_ok"):
        print(f"{r['file']:34s} {r.get('ref_err','')[:90]}")

print()
print("=" * 100)
print("GEOMETRIC DIFF (geomdiff, ref vs tree) — mm3 left each way")
print("=" * 100)
for r in R:
    d = r.get("gdiff_ref_tree")
    if not d:
        continue
    if "error" in d:
        print(f"{r['file']:34s} ERROR {d['error']}")
        continue
    keys = [k for k in d if k not in ("rc", "stderr")]
    parts = []
    for k in keys:
        v = d[k]
        parts.append(f"{v['volume']:.2f}mm3/{v['lumps']}l")
    print(f"{r['file']:34s} {' | '.join(parts)}")

print()
print("=" * 100)
print("GEOMETRIC DIFF (geomdiff, tree vs dsl) — must be empty")
print("=" * 100)
for r in R:
    d = r.get("gdiff_tree_dsl")
    if not d:
        continue
    if "error" in d:
        print(f"{r['file']:34s} ERROR {d['error']}")
        continue
    keys = [k for k in d if k not in ("rc", "stderr")]
    parts = [f"{d[k]['volume']:.2f}mm3/{d[k]['lumps']}l" for k in keys]
    print(f"{r['file']:34s} {' | '.join(parts)}")
