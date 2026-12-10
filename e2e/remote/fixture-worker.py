#!/usr/bin/env python3
"""Synthetic Claude/Codex CLI used only by the disposable SSH worker test."""
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys
import time


def entry(argv):
    cli = Path(sys.argv[0]).name
    assert os.environ["LYNX_FIXTURE_HOST"] == "alpha"
    assert "OPENAI_API_KEY" not in os.environ and "LYNX_HOOK_TOKEN" not in os.environ
    assert "--dangerously-bypass-hook-trust" not in argv
    if cli == "claude":
        settings = json.loads(Path(argv[argv.index("--settings") + 1]).read_text())
        def command(name):
            return shlex.split(settings["hooks"][name][0]["hooks"][0]["command"])
    elif cli == "codex":
        flags = {text.split("=", 1)[0]: text.split("=", 1)[1]
                 for flag, text in zip(argv, argv[1:]) if flag == "-c"}
        assert flags["features.hooks"] == "true"
        assert '"/<session-flags>/config.toml:stop:0:0"' in flags["hooks.state"]
        def command(name):
            encoded = re.search(r'command=(.*),timeout=3', flags[f"hooks.{name}"]).group(1)
            return shlex.split(json.loads(encoded))
    else:
        raise AssertionError(cli)

    def event(name):
        message = json.dumps({"hook_event_name": name, "session_id": f"fixture-{cli}",
                              "source": "startup", "tool_input": "DO-NOT-RELAY-RAW-HOOK"})
        subprocess.run(command(name), check=True, input=message, text=True)

    event("SessionStart")
    event("UserPromptSubmit")
    event("PermissionRequest")
    assert "$(touch CANNOT-EXECUTE-SHELL)" in argv[-1]
    print("fixture ready for approval", flush=True)
    while not Path("allow-fixture-run").exists():
        time.sleep(.05)
    event("PostToolUse")
    Path("worker-result.txt").write_text(f"{cli} ran on alpha\n")
    subprocess.run(["lynx-report", "done", f"Edited worker-result.txt on alpha using {cli}."], check=True)
    event("Stop")
    event("SessionEnd")
    return 0


sys.exit(entry(sys.argv[1:]))
