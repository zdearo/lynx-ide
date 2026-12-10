"""Protocol for the private canvas tmux server. No operation other than create launches a job."""

import os
import re
import shutil
import subprocess
import sys


def persistent_tmux(socket, name):
    if not isinstance(name, str) or not re.fullmatch(r"lynx-[a-f0-9]{64}", name):
        raise ValueError("Invalid SSH terminal identity.")
    if not isinstance(socket, str) or not re.fullmatch(r"lynx-canvas-[a-f0-9]{32}", socket):
        raise ValueError("Invalid SSH terminal host identity.")
    tmux = shutil.which("tmux")
    if not tmux:
        raise ValueError("Install tmux on this host to open or reconnect to a Lynx terminal.")
    # Don't touch the account's own tmux server or the Remote machine terminal.
    # A consistent socket location also works across different login environments.
    env = os.environ.copy()
    env.pop("TMUX", None)
    env.pop("TMUX_TMPDIR", None)
    return [tmux, "-L", socket, "-f", os.devnull], env


def persistent_tmux_run(base, env, args, *, input=None):
    # Every call is bounded; captured output is only command diagnostics.
    return subprocess.run(
        base + args, env=env, input=input, stdout=subprocess.PIPE,
        stderr=subprocess.PIPE, timeout=5, check=False,
    )


def persistent_tmux_exists(base, env, name):
    result = persistent_tmux_run(base + ["-N"], env, ["has-session", "-t", "=" + name])
    if result.returncode == 0:
        return True
    message = result.stderr.decode("utf-8", "replace").strip()
    if result.returncode == 1 and (
        message.startswith(("can't find session:", "no server running on"))
        or message.endswith("(No such file or directory)")
    ):
        return False
    raise ValueError("Could not check the remote terminal: " + (message or "tmux failed"))


class PersistentTerminalUncertain(Exception):
    pass


def persistent_terminal_wire(request):
    try:
        return {"ok": persistent_terminal_dispatch(request)}
    except (PersistentTerminalUncertain, subprocess.TimeoutExpired):
        return {"uncertain": "The host did not confirm whether the remote terminal started."}
    except (ValueError, OSError, WorkspaceError) as error:
        return {"refused": str(error)}


def persistent_terminal_dispatch(request):
    action = request["action"]
    name = request["name"]
    base, env = persistent_tmux(request["socket"], name)
    if action == "exists":
        return persistent_tmux_exists(base, env, name)
    if action == "close":
        # Exact target matching and no implicit server/session creation.
        result = persistent_tmux_run(base + ["-N"], env, ["kill-session", "-t", "=" + name])
        if result.returncode and persistent_tmux_exists(base, env, name):
            raise ValueError("tmux could not close the remote terminal. It is still running.")
        return True
    if action != "create":
        raise ValueError("Unknown SSH terminal action.")

    cols, rows = request["cols"], request["rows"]
    line = request["command"]
    if not (1 <= cols <= 4096 and 1 <= rows <= 4096):
        raise ValueError("Terminal dimensions must be between 1 and 4096.")
    if line is not None and (
        not isinstance(line, str) or len(line.encode("utf-8")) > 2048
        or any(ord(char) < 32 or ord(char) == 127 for char in line)
    ):
        raise ValueError("Run commands containing line breaks or control characters in the SSH shell.")

    import pwd
    path = bound_path(request["checkout"])
    shell = pwd.getpwuid(os.getuid()).pw_shell or "/bin/sh"
    if not os.path.isabs(shell) or not os.path.isfile(shell) or not os.access(shell, os.X_OK):
        raise ValueError("The SSH account does not have an executable login shell.")
    env["SHELL"] = shell
    with directory(path, []) as folder:
        os.fchdir(folder)
    env["PWD"] = path

    # tmux does the existence check and creation atomically. Never use -A:
    # a second Create can't attach and replay input into an existing pane.
    result = persistent_tmux_run(
        base, env,
        ["new-session", "-d", "-s", name, "-x", str(cols), "-y", str(rows)],
    )
    if result.returncode:
        message = result.stderr.decode("utf-8", "replace").strip()
        raise ValueError("Could not create the remote terminal: " + (message or "tmux failed"))

    if line:
        # The line is data from stdin, never a command parsed by tmux's own
        # command grammar. Only the new pane's login shell interprets it.
        buffer = name + "-launch"
        pane = "=" + name + ":"
        result = persistent_tmux_run(base, env, ["load-buffer", "-b", buffer, "-"], input=line.encode("utf-8"))
        if not result.returncode:
            result = persistent_tmux_run(base, env, [
                "paste-buffer", "-d", "-b", buffer, "-t", pane,
                ";", "send-keys", "-t", pane, "Enter",
            ])
        if result.returncode:
            persistent_tmux_run(base, env, ["delete-buffer", "-b", buffer])
            # Remove our newly created pane on a definite setup failure.
            stopped = persistent_tmux_run(base, env, ["kill-session", "-t", "=" + name])
            if stopped.returncode and persistent_tmux_exists(base, env, name):
                raise PersistentTerminalUncertain()
            raise ValueError("Could not send the launch command to the new SSH terminal.")
    return True


def persistent_terminal_attach(socket, name):
    try:
        base, env = persistent_tmux(socket, name)
        # A detached client does not stop the pane. Don't emit an extra tmux
        # status bar inside Lynx. -d retires any stale client after network loss.
        import termios
        import tty
        saved = termios.tcgetattr(0)
        # Don't discard bytes queued just before tmux takes over the SSH tty.
        tty.setraw(0, termios.TCSANOW)
        try:
            result = subprocess.run(
                # set-option parses a pane target: the colon identifies the
                # exact session. attach-session accepts a bare exact name.
                base + ["-N", "set-option", "-t", "=" + name + ":", "status", "off",
                        ";", "attach-session", "-d", "-t", "=" + name],
                env=env, check=False,
            )
        finally:
            termios.tcsetattr(0, termios.TCSANOW, saved)
        if persistent_tmux_exists(base, env, name):
            sys.exit(42)
        # tmux reports success when the last pane exits; retain its final
        # output rather than offering to reconnect to a nonexistent pane.
        sys.exit(0 if result.returncode == 0 else 43)
    except KeyboardInterrupt:
        sys.exit(42)
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        print(str(error), file=sys.stderr)
        sys.exit(42)
