#!/usr/bin/env python3
"""Run the *historic* GPUI/Tauri renderer fixtures, not the production apps."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess

REF = "9aca890474bdb65060cb1fb4bff6acfd09eb9258"
EXPERIMENT = "experiments/team-gpui-vs-tauri"


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--gpui-next", type=Path, required=True)
    parser.add_argument("--tauri-poc", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--phase", choices=["continuous", "expand", "both"], default="both")
    parser.add_argument("--count", type=int, default=100)
    parser.add_argument("--order", choices=["gpui", "tauri"], default="gpui")
    args = parser.parse_args()
    if args.phase in ("expand", "both") and args.count < 48:
        parser.error("the historical expansion matrix requires at least 48 PTYs")
    if not os.environ.get("DISPLAY") or not shutil.which("xdotool"):
        parser.error("a working Linux X11 display and xdotool are required; no frame data without them")
    run("xdotool", "getdisplaygeometry", timeout=3, capture_output=True)
    gpui, tauri = (x.resolve(strict=True) for x in (args.gpui_next, args.tauri_poc))
    root = Path(__file__).resolve().parents[3]
    try:
        run("git", "cat-file", "-e", f"{REF}^{{commit}}", cwd=root, capture_output=True)
    except subprocess.CalledProcessError:
        parser.error("fetch origin poc/team-gpui-vs-tauri to obtain the pinned fixture commit")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    archive = subprocess.check_output(["git", "archive", REF, EXPERIMENT + "/bench"], cwd=root)
    run("tar", "-xf", "-", "-C", str(out), input=archive)
    scripts = out / EXPERIMENT / "bench"
    (out / "fixture-scope.json").write_text(json.dumps({
        "scope": "historical renderer fixtures; not a comparison of production Lynx and native Lynx Next",
        "fixture_commit": REF, "gpui_binary_sha256": sha256(gpui),
        "tauri_poc_binary_sha256": sha256(tauri), "physical_gpu_not_inferred": True,
    }, indent=2) + "\n")
    common = [
        "--gpui", shlex.join([str(gpui), "--benchmark-fixture"]),
        "--tauri", shlex.join([str(tauri)]), "--count", str(args.count),
    ]
    if args.phase in ("continuous", "both"):
        run("python3", str(scripts / "run.py"), *common, "--out", str(out / "continuous"))
    if args.phase in ("expand", "both"):
        marker = out / "pixel-sampler"
        run("cc", "-O2", str(scripts / "x11-marker.c"), "-o", str(marker), "-lX11")
        run(
            "python3", str(scripts / "run-expand.py"), *common, "--marker", str(marker),
            "--staged-tauri", "--order", args.order, "--output", str(out / "expand"),
        )


if __name__ == "__main__":
    main()
