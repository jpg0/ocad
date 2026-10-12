#!/usr/bin/env python3
"""Smoke-test the Engine pool: framing, warm reuse, error phases, timeout and
worker replacement. Run from engine/ after `dune build`."""
import subprocess, sys, time

LIB = sys.argv[1] if len(sys.argv) > 1 else "_build/default/lib"
SERVE = "_build/default/bin/serve.bc"

p = subprocess.Popen([SERVE, LIB, "2", "100"], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
sin, sout = p.stdin, p.stdout

def eval_req(req_id, src, deadline=2000, deg=None):
    b = src.encode()
    tol = f"{deg} " if deg is not None else ""
    sin.write(f"EVAL {req_id} {deadline} {tol}{len(b)}\n".encode() + b); sin.flush()

def control(word):
    sin.write(word.encode() + b"\n"); sin.flush()

def read_frame():
    header = sout.readline().decode().strip().split()
    if header and header[-1].isdigit():
        return header, sout.read(int(header[-1])).decode()
    return header, ""

def expect(cond, what):
    print(("ok   " if cond else "FAIL ") + what)
    if not cond:
        sys.exit(1)

control("PING")
h, _ = read_frame()
expect(h == ["PONG"], "PING -> PONG")

eval_req(1, "cube ~size:(v 2. 2. 2.) ()")
h, pay = read_frame()
expect(h[0] == "OK" and '"type":"Cube"' in pay, "valid edit -> OK + Cube request")

eval_req(2, "cube ~size:(v 0. 1. 1.) ()")
h, pay = read_frame()
expect(h[0] == "ERR" and '"phase":"eval"' in pay, "invalid primitive -> ERR eval")

eval_req(3, "let x =")
h, pay = read_frame()
expect(h[0] == "ERR" and '"phase":"parse"' in pay, "malformed source -> ERR parse")

# Type-checks as a shape (so it gets past type-checking) but never returns.
eval_req(4, "let rec g (u:unit) : shape = g u in g ()", deadline=800)
h, pay = read_frame()
expect(h[0] == "ERR" and '"phase":"timeout"' in pay, "runaway Model -> ERR timeout   [got %s %s]" % (h, pay[:90]))

# The hung worker was killed and replaced, so the pool still answers.
eval_req(5, "sphere ~radius:3. ()")
h, pay = read_frame()
expect(h[0] == "OK", "pool recovered after the timeout")

t0 = time.time()
for i in range(6, 26):
    eval_req(i, "cube ~size:(v 2. 2. 2.) ()")
    read_frame()
print(f"ok   20 warm edits, {(time.time() - t0) / 20 * 1000:.1f} ms each")

# The optional per-request tessellation tolerance reaches to_request unchanged.
eval_req(26, "sphere ~radius:3. ()", deg=2)
h, pay = read_frame()
expect(h[0] == "OK" and '"deg":2' in pay, "explicit ~deg is forwarded to the request")

control("SHUTDOWN")
p.wait(timeout=5)
expect(p.returncode == 0, "SHUTDOWN -> clean exit")
print("pool_smoke: all passed")
