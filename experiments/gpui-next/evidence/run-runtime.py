#!/usr/bin/env python3
"""Run the real Lynx GPUI terminal backend under isolated Linux PTY loads."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--seconds", type=int, default=2)
    parser.add_argument("--counts", type=int, nargs="+", default=[1, 8, 24, 100])
    parser.add_argument("--rates", type=int, nargs="+", default=[0, 20])
    args = parser.parse_args()
    if not 1 <= args.rounds <= 10 or not 1 <= args.seconds <= 10:
        parser.error("rounds and seconds must be 1–10")
    if set(args.counts) - {1, 8, 24, 100} or any(not 0 <= r <= 100 for r in args.rates):
        parser.error("supported PTY counts: 1/8/24/100; rates: 0–100")
    if len(set(args.rates)) != len(args.rates) or len(set(args.counts)) != len(args.counts):
        parser.error("counts and rates must be unique")
    exe = args.bin.resolve(strict=True)
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=False)
    cpu = next(
        (line.partition(":")[2].strip() for line in Path("/proc/cpuinfo").read_text().splitlines()
         if line.startswith("model name")),
        None,
    )
    metadata = {
        "scope": "Lynx GPUI Next PTY/ANSI parser/viewport snapshots; no UI or model requests",
        "binary_sha256": sha256(exe),
        "os": os.uname().sysname,
        "kernel": os.uname().release,
        "architecture": os.uname().machine,
        "cpu_model": cpu,
        "logical_cpus_available": len(os.sched_getaffinity(0)),
        "display_isolated": True,
        "runs": args.rounds, "seconds": args.seconds, "counts": args.counts, "rates_hz": args.rates,
    }
    (out / "environment.json").write_text(json.dumps(metadata, indent=2) + "\n")
    failed = False
    with (out / "runtime.jsonl").open("x") as stream:
        for round_number in range(1, args.rounds + 1):
            order = [(n, rate) for n in args.counts for rate in args.rates]
            if round_number % 2 == 0:
                order.reverse()
            for count, rate in order:
                label = f"pty-{count}-hz{rate}-round{round_number}"
                with tempfile.TemporaryDirectory(prefix="lynx-pty-bench-") as private_home:
                    cmd = [
                        str(exe), "--count", str(count), "--rate", str(rate),
                        "--seconds", str(args.seconds), "--rounds", "1",
                    ]
                    env = {"PATH": os.environ.get("PATH", "/usr/bin:/bin"), "HOME": private_home,
                           "TMPDIR": private_home, "LC_ALL": "C.UTF-8"}
                    try:
                        proc = subprocess.run(
                            cmd, cwd=private_home, env=env, capture_output=True, timeout=65,
                        )
                        (out / f"{label}.log").write_bytes(proc.stderr)
                        lines = proc.stdout.decode("utf-8", "replace").strip().splitlines()
                        if len(lines) != 1:
                            raise ValueError(f"expected one JSON row, got {len(lines)}")
                        row = json.loads(lines[0])
                        if row["kind"] != "native_runtime_trial" or proc.returncode:
                            failed = True
                            row["exit_status"] = proc.returncode
                    except (subprocess.TimeoutExpired, ValueError, KeyError) as error:
                        failed = True
                        row = {"kind": "trial_error", "error": type(error).__name__}
                    row.update(count=count, rate_hz=rate, active_s=args.seconds, round=round_number)
                    stream.write(json.dumps(row) + "\n")
                    stream.flush()
                    print(f'{label}: {row["kind"]}', flush=True)
                time.sleep(0.25)
    return int(failed)


if __name__ == "__main__":
    raise SystemExit(main())
