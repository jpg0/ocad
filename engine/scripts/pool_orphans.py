#!/usr/bin/env python3
"""Orphan regression test: when the supervisor goes away, by SHUTDOWN, SIGTERM
or SIGKILL, its workers must go with it. Run from engine/ after `dune build`."""
import subprocess, sys, time

LIB = sys.argv[1] if len(sys.argv) > 1 else "_build/default/lib"
SERVE = "_build/default/bin/serve.bc"
POOL = 2

def ps(*fields):
    out = subprocess.run(["/bin/ps", *fields], capture_output=True, text=True).stdout
    return out.splitlines()

def workers_of(pid):
    found = []
    for line in ps("-eo", "pid=,ppid=,command="):
        parts = line.split(None, 2)
        if len(parts) == 3 and parts[1] == str(pid) and "worker." in parts[2]:
            found.append(int(parts[0]))
    return sorted(found)

def alive(pid):
    return ps("-o", "pid=", "-p", str(pid)) != []

def wait_for_workers(pid, n, timeout=20.0):
    t0 = time.time()
    while time.time() - t0 < timeout:
        found = workers_of(pid)
        if len(found) >= n:
            return found
        time.sleep(0.1)
    return workers_of(pid)

def wait_gone(pids, timeout=5.0):
    t0 = time.time()
    while time.time() - t0 < timeout:
        left = [p for p in pids if alive(p)]
        if not left:
            return []
        time.sleep(0.1)
    return [p for p in pids if alive(p)]

def expect(cond, what):
    print(("ok   " if cond else "FAIL ") + what)
    if not cond:
        sys.exit(1)

def start():
    p = subprocess.Popen([SERVE, LIB, str(POOL), "100"],
                         stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    found = wait_for_workers(p.pid, POOL)
    expect(len(found) == POOL, "pool of %d workers is up (pids %s)" % (POOL, found))
    return p, found

def no_orphans(pids, how):
    left = wait_gone(pids)
    expect(not left, "%s -> workers gone            [left %s]" % (how, left))

p, found = start()
p.stdin.write(b"SHUTDOWN\n")
p.stdin.flush()
p.wait(timeout=5)
expect(p.returncode == 0, "SHUTDOWN -> supervisor exits 0")
no_orphans(found, "SHUTDOWN")

p, found = start()
p.terminate()
p.wait(timeout=5)
expect(p.returncode == 0, "SIGTERM -> supervisor exits 0            [got %s]" % p.returncode)
no_orphans(found, "SIGTERM")

p, found = start()
p.kill()
p.wait(timeout=5)
no_orphans(found, "SIGKILL")

print("pool_orphans: all passed")
