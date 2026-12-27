"""Demo-only: attribute CPU to each Nx task (by the NX_TASK_* its processes carry), the wheel's container, and idle."""
import os, time
HZ = os.sysconf("SC_CLK_TCK"); CORES = os.cpu_count()
def procs():
    out = {}
    for d in os.listdir("/proc"):
        if not d.isdigit(): continue
        try:
            s = open(f"/proc/{d}/stat").read()
            r = s[s.rindex(")")+2:].split()
            out[int(d)] = (int(r[1]), int(r[11])+int(r[12]), int(r[13])+int(r[14]), s[s.index("(")+1:s.rindex(")")])
        except (OSError, ValueError): pass
    return out
def nxtask(p):
    try: e = dict(x.split("=", 1) for x in open(f"/proc/{p}/environ", errors="replace").read().split("\0") if "=" in x)
    except OSError: return None
    a, b = e.get("NX_TASK_TARGET_PROJECT"), e.get("NX_TASK_TARGET_TARGET")
    return f"{a}:{b}" if a and b else None
def busy():
    v = [int(x) for x in open("/proc/stat").readline().split()[1:]]
    return sum(v[:3])+sum(v[5:8]), v[3], v[4]
name_of = {}; task = {}; kinds = {}
seen = {p: v[1] for p, v in procs().items()}
last_p = procs()
def label(pid, p):
    if pid in name_of: return name_of[pid]
    chain = []; q = pid
    while q in p and q > 1: chain.append(q); q = p[q][0]
    t = "other"
    for c in reversed(chain):
        if "containerd-shim" in p[c][3]: t = "WHEEL container"; break
        n = nxtask(c)
        if n: t = n; break
    name_of[pid] = t
    return t
def raw():
    return [int(x) for x in open("/proc/stat").readline().split()[1:9]]
raw0 = raw()
start = time.time(); b0 = last = busy(); mark = start; prints = 0
while True:
    time.sleep(1)
    p = procs()
    for pid, (pp, own, reaped, name) in p.items():
        d = max(0, own - seen.get(pid, 0)); seen[pid] = own
        if not d: continue
        if pid not in name_of:
            chain = []; q = pid
            while q in p and q > 1: chain.append(q); q = p[q][0]
            t = "other"
            for c in reversed(chain):
                if "containerd-shim" in p[c][3]: t = "WHEEL container"; break
                n = nxtask(c)
                if n: t = n; break
            name_of[pid] = t
        t = name_of[pid]; task[t] = task.get(t, 0) + d; kinds[(t, name)] = kinds.get((t, name), 0) + d
    gone = {}
    for pid, (pp, own, reaped, name) in last_p.items():
        if pid not in p: gone[pp] = gone.get(pp, 0) + own + reaped
    for pid, (pp, own, reaped, name) in p.items():
        before = last_p[pid][2] if pid in last_p else 0
        d = reaped - before - gone.get(pid, 0)
        if d > 0:
            t = label(pid, p); task[t] = task.get(t, 0) + d; k = (t, "short:" + name); kinds[k] = kinds.get(k, 0) + d
    last_p = p
    now = time.time()
    if now - mark >= float(os.environ.get("EVERY", 120)):
        b = busy(); w = now - mark; mark = now; prints += 1
        db = [(x - y)/HZ/w for x, y in zip(b, last)]; last = b
        print(f"CPUSAMPLE {time.strftime('%H:%M:%S', time.gmtime())} t={(now-start)/60:.1f}m busy={db[0]:.2f} idle={db[1]:.2f} iowait={db[2]:.2f} of {CORES} cores; busy so far {(b[0]-b0[0])/HZ:.0f}s, attributed {sum(task.values())/HZ:.0f}s; user/nice/system/idle/iowait/irq/softirq/steal {[round((x-y)/HZ) for x, y in zip(raw(), raw0)]}", flush=True)
        if prints % 2 == 0:
            for t, v in sorted(task.items(), key=lambda kv: -kv[1])[:36]:
                ks = sorted(((k[1], x) for k, x in kinds.items() if k[0] == t), key=lambda kv: -kv[1])[:9]
                print(f"CPUSAMPLE   {v/HZ:6.0f}s {t}  [{', '.join(f'{a} {x/HZ:.0f}' for a, x in ks)}]", flush=True)
