#!/usr/bin/env python3
"""Benchmark inline terminal expansion with both internal and X11-visible probes."""
import argparse
from collections import Counter
import json
import os
from pathlib import Path
import shlex
import statistics
import subprocess
import sys
import time

from run import call, stats, stop

SIZES=(1,8,24,48)
EXPECTED=Counter({i:5 for i in SIZES})

def load_events(path, prefix=None):
    if not path.exists(): return []
    entries=[]
    for line in path.read_text(errors="replace").splitlines():
        if prefix:
            if not line.startswith(prefix): continue
            line=line[len(prefix):]
        try:
            value=json.loads(line)
        except ValueError:
            continue  # writer may be appending this line right now
        if isinstance(value,dict):
            entries.append(value)
    return entries

def run(args,engine,mode="burst"):
    d=args.output/(engine if mode=="burst" else f"{engine}-{mode}")
    d.mkdir(parents=True,exist_ok=True)
    for file in ("metrics.jsonl","frames.jsonl","app.log","result.json"):
        (d/file).unlink(missing_ok=True)
    env=os.environ.copy()
    env["LYNX_POC_COUNT"]=str(args.count)
    env["LYNX_POC_RATE"]=str(args.rate)
    for k,leaf in (("HOME","home"),("XDG_DATA_HOME","data"),("XDG_STATE_HOME","state"),
                   ("XDG_CONFIG_HOME","config"),("XDG_CACHE_HOME","cache")):
        p=d/leaf
        p.mkdir(exist_ok=True)
        env[k]=str(p)
    env["NO_PROXY"]=env["no_proxy"]="127.0.0.1,localhost"
    for k in ("HTTP_PROXY","HTTPS_PROXY","ALL_PROXY","http_proxy","https_proxy","all_proxy"):
        env.pop(k,None)
    source=app=sampler=None
    with (d/"fixture.log").open("w") as flog, (d/"app.log").open("w") as alog, (d/"frames.jsonl").open("w") as frames:
        try:
            source=subprocess.Popen([sys.executable,str(Path(__file__).with_name("fixture.py")),"--count",str(args.count),
                   "--rate",str(args.rate),"--metrics",str(d/"metrics.jsonl")],env=env,stdout=flog,stderr=subprocess.STDOUT,start_new_session=True)
            for _ in range(100):
                try:
                    if stats()["live"]==args.count: break
                except OSError: pass
                if source.poll() is not None: raise RuntimeError(f"{engine} fixture exited")
                time.sleep(.1)
            else: raise RuntimeError(f"{engine}: needed {args.count} live PTYs")
            app=subprocess.Popen(shlex.split(getattr(args,engine)),env=env,stdout=alog,stderr=subprocess.STDOUT,start_new_session=True)
            for _ in range(200):
                if app.poll() is not None: raise RuntimeError(f"{engine} exited: {d/'app.log'}")
                try:
                    ids=call(["xdotool","search","--onlyvisible","--name",getattr(args,engine+"_title")],env,timeout=2)
                    if ids: wid=ids.splitlines()[-1]; break
                except subprocess.SubprocessError: pass
                time.sleep(.1)
            else: raise RuntimeError(f"{engine}: no native window")
            for command in ([ "windowsize",wid,"1280","800"],["windowmove",wid,"0","0"],["windowfocus","--sync",wid]):
                call(["xdotool",*command],env,timeout=3)
            time.sleep(args.warmup)
            sampler=subprocess.Popen([args.marker,wid],env=env,stdout=frames,stderr=alog,start_new_session=True)
            time.sleep(.1)
            before=stats()
            begin=time.monotonic()
            call(["xdotool","key","F7" if mode=="staged" else "F8"],env,timeout=3)
            deadline=begin+args.timeout
            records=[]
            while time.monotonic()<deadline:
                loaded=load_events(d/"app.log","POC_EXPAND ") if engine=="gpui" else load_events(d/"metrics.jsonl")
                records=[r for r in loaded if r.get("size") in SIZES and "all_ready_ms" in r]
                if Counter(x["size"] for x in records)==EXPECTED:
                    break
                if app.poll() is not None: raise RuntimeError(f"{engine} exited mid-suite")
                time.sleep(.15)
            time.sleep(.2)
            after=stats()
            stop(sampler); sampler=None
            marks=[m for m in load_events(d/"frames.jsonl") if m.get("green")]
            records.sort(key=lambda x: x["start_epoch_ms"])
            for i,r in enumerate(records):
                epoch=r["start_epoch_ms"]
                limit=records[i+1]["start_epoch_ms"] if i+1<len(records) else epoch+30000
                events=[m for m in marks if epoch-4 <= m["epoch_ms"] < limit-4]
                r["marker_transitions"]=len(events)
                r["x11_all_ready_ms"]=round(events[0]["epoch_ms"]-epoch,3) if len(events)==1 else None
            result={"engine":engine,"mode":mode,"active_ptys":after["live"],"rate_per_terminal":args.rate,
                    "source_chunks_per_s":(after["seq"]-before["seq"])/(time.monotonic()-begin),"records":records,
                    "all_batches":Counter(r["size"] for r in records)==EXPECTED,
                    "visible_markers":len(marks)}
            (d/"result.json").write_text(json.dumps(result,indent=2)+"\n")
            print(json.dumps({k:v for k,v in result.items() if k!="records"}),flush=True)
            if not result["all_batches"] or after["live"]!=args.count:
                raise RuntimeError(f"{engine}: incomplete benchmark, see {d/'result.json'}")
            return result
        finally:
            stop(sampler)
            stop(app)
            stop(source)

def median_values(rows,key):
    xs=[r[key] for r in rows if r.get(key) is not None]
    return round(statistics.median(xs),2) if xs else None

def summarize(results):
    comparisons=[]
    for run in results:
        for size in SIZES:
            rows=[r for r in run["records"] if r["size"]==size]
            top=lambda k: round(max(r[k] for r in rows if r.get(k) is not None),2) if any(r.get(k) is not None for r in rows) else None
            comparisons.append({"engine":run["engine"],"mode":run["mode"],"expanded":size,"trials":len(rows),
                "first_frame_median_ms":median_values(rows,"first_frame_ms"),
                "all_ready_callback_median_ms":median_values(rows,"all_ready_ms"),
                "all_ready_x11_median_ms":median_values(rows,"x11_all_ready_ms"),
                "all_ready_x11_worst_ms":top("x11_all_ready_ms"),
                "gap_median_ms":median_values(rows,"max_gap_ms"),
                "gap_worst_ms":top("max_gap_ms"),
                "fully_open_trials":sum(r.get("all_ready_ms") is not None and r.get("ready_count",r.get("hydrated",0))==size for r in rows),
                "lost_chunks":sum(r.get("lost",0) for r in rows),
                "visible_trials":sum(r.get("x11_all_ready_ms") is not None for r in rows)})
    return comparisons

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--gpui",required=True)
    p.add_argument("--tauri",required=True)
    p.add_argument("--gpui-title",default="GPUI")
    p.add_argument("--tauri-title",default="Tauri")
    p.add_argument("--output",type=lambda s:Path(s).absolute(),default=Path("expand-runs").absolute())
    p.add_argument("--warmup",type=float,default=9.0)
    p.add_argument("--timeout",type=float,default=120)
    p.add_argument("--rate",type=float,default=20)
    p.add_argument("--count",type=int,default=100)
    p.add_argument("--marker",default="lynx-x11-marker")
    p.add_argument("--order",choices=("gpui","tauri"),default="gpui",help="Run this engine first")
    p.add_argument("--staged-tauri",action="store_true",help="Also measure Tauri with one terminal mount per frame (F7)")
    args=p.parse_args()
    other="tauri" if args.order=="gpui" else "gpui"
    results=[run(args,k) for k in (args.order,other)]
    if args.staged_tauri: results.append(run(args,"tauri","staged"))
    (args.output/"results.json").write_text(json.dumps(results,indent=2)+"\n")
    summary=summarize(results)
    (args.output/"summary.json").write_text(json.dumps(summary,indent=2)+"\n")
    print(json.dumps(summary,indent=2))

if __name__=="__main__": main()
