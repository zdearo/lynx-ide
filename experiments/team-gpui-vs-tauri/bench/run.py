#!/usr/bin/env python3
"""Run identical isolated PTY workloads against real desktop windows; Linux/X11."""
import argparse, json, os, re, shlex, shutil, signal, statistics, subprocess, sys, time
from pathlib import Path
from urllib.request import urlopen

def pct(xs,p):
    if not xs: return None
    xs=sorted(xs)
    return xs[min(len(xs)-1,max(0,int((len(xs)-1)*p+.5)))]

def tree(root):
    # WebKit helpers need not be on the spawning thread's /proc children list.
    # A fresh application session plus an explicit PPID closure catches both.
    snapshot={}
    for base in Path("/proc").iterdir():
        if not base.name.isdecimal(): continue
        try:
            stat=base.joinpath("stat").read_text().rsplit(")",1)[1].split()
            snapshot[int(base.name)]=(int(stat[1]),int(stat[3]),int(stat[11])+int(stat[12]))
        except (FileNotFoundError,ProcessLookupError,PermissionError,ValueError,IndexError):
            continue
    targets={root}
    targets.update(pid for pid,(_,sid,_) in snapshot.items() if sid==root)
    while True:
        extra={pid for pid,(ppid,_,_) in snapshot.items() if ppid in targets}-targets
        if not extra: break
        targets.update(extra)
    out={}
    for pid in targets & snapshot.keys():
        try:
            mem=Path("/proc",str(pid),"smaps_rollup").read_text()
            if (pm:=re.search(r"^Pss:\s+(\d+)",mem,re.M)) and (rm:=re.search(r"^Rss:\s+(\d+)",mem,re.M)):
                out[pid]=(snapshot[pid][2],int(pm[1]),int(rm[1]))
        except (FileNotFoundError,ProcessLookupError,PermissionError):
            continue
    return out

def call(cmd, env, **kw):
    return subprocess.run(cmd,env=env,check=True,text=True,stdout=subprocess.PIPE,stderr=subprocess.PIPE,**kw).stdout.strip()

def stop(proc):
    if proc is None: return
    if proc.poll() is None:
        try: os.killpg(proc.pid,signal.SIGTERM); proc.wait(timeout=5)
        except ProcessLookupError: pass
        except subprocess.TimeoutExpired:
            os.killpg(proc.pid,signal.SIGKILL); proc.wait(timeout=5)

def stats():
    with urlopen("http://127.0.0.1:8765/stats",timeout=2) as r:
        return json.load(r)

def shot(env,wid,path):
    if shutil.which("import",path=env["PATH"]):
        try: call(["import","-window",wid,str(path)],env,timeout=4)
        except subprocess.SubprocessError: pass

def run(args,kind,rate,rep):
    d=args.out/f"{kind}-r{rate}-n{rep:02}"
    d.mkdir(parents=True,exist_ok=True)
    metrics=(d/"metrics.jsonl").absolute(); metrics.unlink(missing_ok=True)
    env=os.environ.copy()
    env["NO_PROXY"]=env["no_proxy"]="127.0.0.1,localhost"
    env["LYNX_POC_URL"]="http://127.0.0.1:8765"
    env["LYNX_POC_RATE"]=str(rate)
    env["LYNX_POC_COUNT"]=str(args.count)
    env["LYNX_POC_METRICS"]=str(metrics)
    home=d/"home"
    for key,name in [("HOME",""),("XDG_CONFIG_HOME","config"),("XDG_CACHE_HOME","cache"),("XDG_STATE_HOME","state"),("XDG_DATA_HOME","data")]:
        path=home/name
        path.mkdir(parents=True,exist_ok=True)
        env[key]=str(path)
    for proxy in ["HTTP_PROXY","HTTPS_PROXY","ALL_PROXY","http_proxy","https_proxy","all_proxy"]:
        env.pop(proxy,None)
    f=a=None
    with (d/"fixture.log").open("w") as flog, (d/"app.log").open("w") as alog:
        try:
            f=subprocess.Popen([sys.executable,str(Path(__file__).with_name("fixture.py")), "--count",str(args.count),"--rate",str(rate),"--metrics",str(metrics)],stdout=flog,stderr=subprocess.STDOUT,start_new_session=True,env=env)
            for i in range(100):
                try:
                    if stats()["live"]==args.count: break
                except OSError: pass
                if f.poll() is not None: raise RuntimeError("fixture exited")
                time.sleep(.1)
            else: raise RuntimeError("fixture never reached requested session count")
            t0=time.monotonic()
            a=subprocess.Popen(shlex.split(getattr(args,kind)),stdout=alog,stderr=subprocess.STDOUT,start_new_session=True,env=env)
            wid=None
            for i in range(200):
                if a.poll() is not None: raise RuntimeError(f"{kind} exited {a.returncode}; see {d/'app.log'}")
                try:
                    pattern=getattr(args,kind+"_title")
                    wins=call(["xdotool","search","--onlyvisible","--name",pattern],env,timeout=2)
                    if wins: wid=wins.splitlines()[-1]; break
                except subprocess.SubprocessError: pass
                time.sleep(.1)
            if not wid: raise RuntimeError(f"{kind} window not found; see {d/'app.log'}")
            window_s=time.monotonic()-t0
            call(["xdotool","windowsize",wid,"1280","800"],env,timeout=3)
            call(["xdotool","windowmove",wid,"0","0"],env,timeout=3)
            call(["xdotool","windowfocus","--sync",wid],env,timeout=3)
            time.sleep(args.warmup)
            if rep==1: shot(env,wid,d/"canvas.png")
            b=stats()
            start=time.monotonic()
            prev=tree(a.pid)
            ticks=0; samps=[]
            call(["xdotool","key","F9"],env,timeout=3)
            while time.monotonic()-start<args.seconds:
                if a.poll() is not None: raise RuntimeError(f"{kind} exited during benchmark")
                cur=tree(a.pid)
                ticks+=sum(now[0]-(prev[pid][0] if pid in prev else now[0]) for pid,now in cur.items())
                samps.append([sum(x[1] for x in cur.values()),sum(x[2] for x in cur.values()),len(cur)])
                prev=cur
                time.sleep(.25)
            elapsed=time.monotonic()-start
            end=stats()
            time.sleep(.5)
            data=[]
            if metrics.exists():
                data.extend(json.loads(line) for line in metrics.read_text().splitlines() if line)
            if not data:
                for line in (d/"app.log").read_text(errors="replace").splitlines():
                    if "POC_METRICS " in line:
                        try: data.append(json.loads(line.split("POC_METRICS ",1)[1]))
                        except ValueError: pass
            result=dict(app=kind,rate_requested=rate,count=args.count,rep=rep,measure_seconds=elapsed,
                time_to_visible_window_s=window_s,live_pty=end["live"],actual_chunks_per_s=(end["seq"]-b["seq"])/elapsed,
                actual_bytes_per_s=(end["bytes"]-b["bytes"])/elapsed,
                app_cpu_cores=ticks/os.sysconf("SC_CLK_TCK")/elapsed, app_pss_peak_mib=max(x[0] for x in samps)/1024,
                app_rss_peak_mib=max(x[1] for x in samps)/1024,app_processes=max(x[2] for x in samps),
                sample_count=len(samps),render_metrics=data,valid=bool(data))
            (d/"result.json").write_text(json.dumps(result,indent=2)+"\n")
            print(json.dumps({**result, "render_metrics": [{k:v for k,v in m.items() if k != "frame_ms"} for m in data]}),flush=True)
            return result
        finally:
            stop(a); stop(f)

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--gpui",required=True)
    p.add_argument("--tauri",required=True)
    p.add_argument("--gpui-title",default="GPUI")
    p.add_argument("--tauri-title",default="Tauri")
    p.add_argument("--count",type=int,default=100)
    p.add_argument("--rates",type=float,nargs="+",default=[0,5,20])
    p.add_argument("--reps",type=int,default=3)
    p.add_argument("--seconds",type=float,default=12)
    p.add_argument("--warmup",type=float,default=3)
    p.add_argument("--out",type=Path,default=Path("runs"))
    args=p.parse_args()
    args.out=args.out.absolute(); args.out.mkdir(parents=True,exist_ok=True)
    if not os.environ.get("DISPLAY"): p.error("set DISPLAY, for example with Xvfb")
    if not (args.count>=1 and args.reps>=1 and args.seconds>=1): p.error("positive arguments required")
    results=[]
    for rate in args.rates:
        for rep in range(1,args.reps+1):
            for kind in (("gpui","tauri") if rep%2 else ("tauri","gpui")):
                results.append(run(args,kind,rate,rep))
    (args.out/"results.json").write_text(json.dumps(results,indent=2)+"\n")
    if not all(x["valid"] for x in results): sys.exit("missing render metrics; inspect the app logs")

if __name__=="__main__": main()
