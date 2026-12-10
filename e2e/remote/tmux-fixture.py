#!/usr/bin/env python3
"""Test-only tmux protocol double with a real long-lived shell and PTY.

Selected explicitly by ssh-fixture.py when the test environment cannot run tmux.
Per-host HOME directories isolate the sessions. File queues keep the test
portable without a Unix-domain listener; production always uses tmux.
"""
import contextlib
import os
from pathlib import Path
import pty
import re
import select
import signal
import subprocess
import sys
import termios
import time
import tty


def spool():
    directory = Path.home() / ".lynx-tmux-fixture"
    directory.mkdir(mode=0o700, exist_ok=True)
    return directory


def session(value):
    name = value.removeprefix("=").removesuffix(":")
    assert re.fullmatch(r"lynx-[a-f0-9]{64}", name)
    return spool() / name


def append(path, data):
    with path.open("ab", buffering=0) as file:
        file.write(data)


def supervisor(folder):
    shell, master = pty.fork()
    if shell == 0:
        os.execv("/bin/bash", ["/bin/bash", "--noprofile", "--norc", "-i"])
    signal.signal(signal.SIGTERM, lambda *args: sys.exit(0))
    (folder / "pid").write_text(str(os.getpid()), encoding="ascii")
    try:
        with (folder / "input").open("rb", buffering=0) as pending:
            while True:
                data = pending.read(4096)
                if data:
                    os.write(master, data)
                if select.select([master], [], [], 0.02)[0]:
                    try:
                        data = os.read(master, 65536)
                    except OSError:
                        break
                    if not data:
                        break
                    append(folder / "output", data)
    finally:
        os.close(master)
        with contextlib.suppress(ProcessLookupError):
            os.kill(shell, signal.SIGHUP)
        with contextlib.suppress(ChildProcessError):
            os.waitpid(shell, 0)
        with contextlib.suppress(FileNotFoundError):
            (folder / "pid").unlink()


def attach(folder):
    saved = termios.tcgetattr(0) if os.isatty(0) else None
    if saved:
        tty.setraw(0, termios.TCSANOW)
    try:
        with (folder / "output").open("rb", buffering=0) as transcript:
            while True:
                data = transcript.read(65536)
                if data:
                    sys.stdout.buffer.write(data)
                    sys.stdout.buffer.flush()
                if not (folder / "pid").is_file():
                    return
                if select.select([0], [], [], 0.025)[0]:
                    data = os.read(0, 65536)
                    if not data:
                        return
                    append(folder / "input", data)
    finally:
        if saved:
            with contextlib.suppress(OSError):
                termios.tcsetattr(0, termios.TCSANOW, saved)


def start_session(folder):
    (folder / "input").write_bytes(b"")
    (folder / "output").write_bytes(b"")
    subprocess.Popen(
        [sys.executable, str(Path(__file__).resolve()), "supervise", str(folder)],
        stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        start_new_session=True,
    )
    deadline = time.monotonic() + 3
    while not (folder / "pid").is_file():
        if time.monotonic() > deadline:
            return False
        time.sleep(0.015)
    return True


def main(args):
    if args[0] == "supervise":
        supervisor(Path(args[1]))
        return 0
    assert args[0] == "-L" and args[2:4] == ["-f", os.devnull], args
    if args[1] == "lynx-ide":
        # The machine shell is separate from a canvas terminal: the only
        # accepted host operation is attach-or-create by registered host id.
        assert args[4:7] == ["new-session", "-A", "-s"] and len(args) == 8, args
        assert re.fullmatch(r"lynx-host-[a-f0-9]{32}", args[7]), args
        folder = spool() / args[7]
        folder.mkdir(mode=0o700, exist_ok=True)
        if not (folder / "pid").is_file() and not start_session(folder):
            return 1
        attach(folder)
        return 0
    assert re.fullmatch(r"lynx-canvas-[a-f0-9]{32}", args[1]), args
    args = args[4:]
    no_start = args[0] == "-N"
    if no_start:
        args = args[1:]
    mode = args[0]
    if mode in ("has-session", "set-option"):
        assert no_start, "attach and lookup must not start tmux"

    if mode == "new-session":
        assert "-d" in args and "-A" not in args
        folder = session(args[args.index("-s") + 1])
        try:
            folder.mkdir(mode=0o700)
        except FileExistsError:
            sys.stderr.write("duplicate session\n")
            return 1
        return 0 if start_session(folder) else 1
    if mode in ("load-buffer", "delete-buffer"):
        name = args[args.index("-b") + 1]
        assert re.fullmatch(r"lynx-[a-f0-9]{64}-launch", name)
        path = spool() / name
        if mode == "load-buffer":
            path.write_bytes(sys.stdin.buffer.read())
        else:
            path.unlink(missing_ok=True)
        return 0

    target_arg = args[args.index("-t") + 1]
    if mode == "set-option" and not target_arg.endswith(":"):
        # tmux parses set-option's target as a pane. A bare =name is
        # not an exact session there, unlike the target of attach-session.
        sys.stderr.write("no current session\n")
        return 1
    target = session(target_arg)
    pid = target / "pid"
    if not pid.is_file():
        sys.stderr.write(f"can't find session: {target.name}\n")
        return 1
    if mode == "has-session":
        return 0
    if mode == "kill-session":
        try:
            os.killpg(int(pid.read_text(encoding="ascii")), signal.SIGTERM)
        except ProcessLookupError:
            pass
        pid.unlink(missing_ok=True)
    elif mode == "paste-buffer":
        buf = spool() / args[args.index("-b") + 1]
        assert args[-4:] == ["send-keys", "-t", "=" + target.name + ":", "Enter"]
        append(target / "input", buf.read_bytes() + b"\r")
        buf.unlink()
    elif mode == "set-option":
        assert args[:6] == ["set-option", "-t", "=" + target.name + ":", "status", "off", ";"]
        assert args[-4:] == ["attach-session", "-d", "-t", "=" + target.name]
        attach(target)
    else:
        raise AssertionError(f"Unexpected tmux argument: {args!r}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
