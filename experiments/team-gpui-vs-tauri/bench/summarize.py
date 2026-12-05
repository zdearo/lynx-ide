#!/usr/bin/env python3
import json, statistics, sys
from itertools import groupby
from pathlib import Path

def pct(values,q):
    v=sorted(values)
    return v[round((len(v)-1)*q)] if v else None

def med(values):
    return statistics.median(values) if values else None

def summarize(results):
    for (rate,app),rows in groupby(sorted(results,key=lambda r:(r['rate_requested'],r['app'])),key=lambda r:(r['rate_requested'],r['app'])):
        recs=list(rows)
        metrics=[x['render_metrics'][-1] for x in recs if x['render_metrics']]
        frames=[v for m in metrics for v in m.get('frame_ms',[])]
        def mean_of(key): return med([r[key] for r in recs])
        def med_p(q): return med([pct(m.get('frame_ms',[]),q) for m in metrics if m.get('frame_ms')])
        yield dict(rate_per_terminal=rate, app=app, runs=len(recs), valid=len(metrics),
                   source_chunks_per_s=round(mean_of('actual_chunks_per_s'),1),
                   source_kib_per_s=round(mean_of('actual_bytes_per_s')/1024,1),
                   application_pss_mib=round(mean_of('app_pss_peak_mib'),1),
                   application_cpu_cores=round(mean_of('app_cpu_cores'),3),
                   frame_interval_p50_ms=med_p(.5),
                   frame_interval_p95_ms=med_p(.95),
                   frame_interval_p99_ms=med_p(.99),
                   frames_over_50ms=med([sum(v>50 for v in m.get('frame_ms',[])) for m in metrics]),
                   worst_frame_interval_ms=max(frames,default=None),
                   consumed=[m.get('rows') for m in metrics],
                   echo_ms=[m.get('echo_ms') for m in metrics])

if __name__=='__main__':
    print(json.dumps(list(summarize(json.loads(Path(sys.argv[1]).read_text()))),indent=2))
