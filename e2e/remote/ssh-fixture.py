#!/usr/bin/env python3
"""Disposable, authenticated loopback SSH hosts. Requires the test dependency asyncssh."""

import argparse
import asyncio
import contextlib
import functools
import json
import os
from pathlib import Path
import shlex
import shutil
import signal
import subprocess

import asyncssh

LOOPBACK = "127.0.0.1"
REMOTE_PORT = 4173


class Host(asyncssh.SSHServer):
    def __init__(self, http_port, connections, forward_override):
        self.http_port = http_port
        self.connections = connections
        self.forward_override = forward_override

    def connection_made(self, connection):
        self.connection = connection
        self.connections.add(connection)

    def connection_lost(self, _error):
        self.connections.discard(self.connection)

    def connection_requested(self, host, port, _origin, _origin_port):
        if host == LOOPBACK and port == REMOTE_PORT:
            target = self.http_port
            if self.forward_override:
                try:
                    target = int(self.forward_override.read_text(encoding="ascii"))
                except (OSError, ValueError):
                    pass
            if 1 <= target <= 65535:
                return self.connection.forward_connection(LOOPBACK, target)
        return False


async def http_response(name, reader, writer):
    try:
        await asyncio.wait_for(reader.readuntil(b"\r\n\r\n"), 3)
        body = name.encode()
        writer.write(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n"
            + f"Content-Length: {len(body)}\r\nConnection: close\r\n\r\n".encode()
            + body
        )
        await writer.drain()
    except (OSError, TimeoutError, asyncio.IncompleteReadError, asyncio.LimitOverrunError):
        pass
    finally:
        writer.close()
        with contextlib.suppress(OSError):
            await writer.wait_closed()


async def copy(source, target=None):
    while chunk := await source.read(64 * 1024):
        if target is not None:
            target.write(chunk)
            await target.drain()


async def run_command(root, env, process, command=None):
    child = await asyncio.create_subprocess_exec(
        "/bin/sh",
        "-c",
        command or process.command or "exec /bin/sh",
        cwd=root,
        env=env,
        stdin=asyncio.subprocess.PIPE,
        stdout=asyncio.subprocess.PIPE,
        stderr=asyncio.subprocess.PIPE,
        start_new_session=True,
    )

    async def send_input():
        try:
            await copy(process.stdin, child.stdin)
        except OSError:
            pass
        finally:
            child.stdin.close()

    async def finish_command():
        await asyncio.gather(copy(child.stdout, process.stdout), copy(child.stderr, process.stderr))
        await child.wait()
        process.exit(child.returncode)

    tasks = [
        asyncio.create_task(send_input()),
        asyncio.create_task(finish_command()),
        asyncio.create_task(process.wait_closed()),
    ]
    try:
        await asyncio.wait(tasks[1:], return_when=asyncio.FIRST_COMPLETED)
        for task in tasks:
            if task.done():
                task.result()
    except (OSError, asyncssh.Error):
        pass
    finally:
        for task in tasks:
            task.cancel()
        await asyncio.gather(*tasks, return_exceptions=True)
        with contextlib.suppress(ProcessLookupError):
            os.killpg(child.pid, signal.SIGKILL)
        child.stdin.close()
        await asyncio.gather(copy(child.stdout), copy(child.stderr), child.wait())
        with contextlib.suppress(OSError):
            await child.stdin.wait_closed()


async def run_pty_command(root, env, process):
    """An optional real host-side PTY for terminal acceptance tests."""
    import errno
    import fcntl
    import pty
    import struct
    import sys
    import termios

    master, slave = pty.openpty()
    os.set_blocking(master, False)
    loop = asyncio.get_running_loop()
    child = None

    def resize(width, height, pixel_width, pixel_height):
        dims = (height or 24, width or 80, pixel_width, pixel_height)
        fcntl.ioctl(master, termios.TIOCSWINSZ, struct.pack("HHHH", *dims))

    async def fd_ready(writing):
        ready = loop.create_future()

        def notify():
            if not ready.done():
                ready.set_result(None)

        add = loop.add_writer if writing else loop.add_reader
        remove = loop.remove_writer if writing else loop.remove_reader
        add(master, notify)
        try:
            await ready
        finally:
            remove(master)

    async def send_input():
        while True:
            try:
                data = await process.stdin.read(64 * 1024)
            except asyncssh.TerminalSizeChanged as event:
                resize(event.width, event.height, event.pixwidth, event.pixheight)
                continue
            if not data:
                # SSH channel EOF closes the transport; it is not a Ctrl-D
                # keystroke. Injecting one here would stop a detached tmux job.
                return
            block = memoryview(data)
            while block:
                try:
                    block = block[os.write(master, block):]
                except BlockingIOError:
                    await fd_ready(True)

    async def save_output():
        while True:
            try:
                block = os.read(master, 64 * 1024)
            except BlockingIOError:
                await fd_ready(False)
                continue
            except OSError as error:
                if error.errno == errno.EIO:  # The shell closed the slave side.
                    return
                raise
            if not block:
                return
            process.stdout.write(block)
            await process.stdout.drain()

    tasks = []
    try:
        resize(*process.get_terminal_size())
        tty_env = {**env, "TERM": process.get_terminal_type() or "xterm-256color"}
        # Give the subprocess a controlling terminal, as sshd does. The
        # launcher is fixed; the remote program remains the requested argv.
        initialize_tty = (
            "import fcntl,os,sys,termios;"
            "os.setsid();fcntl.ioctl(0,termios.TIOCSCTTY,0);"
            "os.execv('/bin/sh',['sh','-c',sys.argv[1]])"
        )
        child = await asyncio.create_subprocess_exec(
            sys.executable, "-c", initialize_tty, process.command or "exec /bin/sh",
            cwd=root, env=tty_env, stdin=slave, stdout=slave, stderr=slave,
        )
        os.close(slave)
        slave = None
        tasks = [
            asyncio.create_task(send_input()),
            asyncio.create_task(save_output()),
            asyncio.create_task(process.wait_closed()),
        ]
        done, _ = await asyncio.wait(tasks[1:], return_when=asyncio.FIRST_COMPLETED)
        if tasks[1] in done:
            tasks[1].result()
            await child.wait()
            process.exit(child.returncode)
    finally:
        for task in tasks:
            task.cancel()
        await asyncio.gather(*tasks, return_exceptions=True)
        if slave is not None:
            os.close(slave)
        os.close(master)
        if child is not None and child.returncode is None:
            with contextlib.suppress(ProcessLookupError):
                os.killpg(child.pid, signal.SIGKILL)
            # Before the launcher reaches setsid(), kill its PID as well.
            with contextlib.suppress(ProcessLookupError):
                child.kill()
            await child.wait()


def create_repo(directory, name):
    home = directory / name / "home"
    home.mkdir(parents=True)
    root = directory / name / "checkout"
    root.mkdir()
    env = {
        "HOME": str(home),
        "PATH": os.environ["PATH"],
        "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_CONFIG_GLOBAL": os.devnull,
        "LANG": "C.UTF-8",
        "LYNX_FIXTURE_HOST": name,
    }
    (root / "README.md").write_text(f"# Fixture {name}\n", encoding="utf-8")
    (root / ".gitignore").write_text("ignored/\n", encoding="utf-8")
    for args in (
        ["init", "-q", "-b", "main"],
        ["add", "--", "."],
        [
            "-c", "user.name=Fixture", "-c", "user.email=fixture@example.test",
            "commit", "-qm", "Fixture",
        ],
    ):
        subprocess.run(["git", "-C", root, *args], env=env, check=True)
    return home, root, env


def ssh_path(path):
    return '"' + str(path).replace("%", "%%").replace("\\", "\\\\").replace('"', '\\"') + '"'


class FixtureHost:
    def __init__(self, directory, name, http_port, root, env, authorized, allow_override, host_pty):
        self.offline = directory / f"{name}.offline"
        self.state = directory / f"{name}.state"
        self.connections = set()
        self.commands = set()
        self.listener = None
        self.port = 0
        self.root = root
        self.env = env
        self.host_pty = host_pty
        self.options = {
            "server_factory": functools.partial(
                Host, http_port, self.connections,
                directory / f"{name}.forward" if allow_override else None,
            ),
            "server_host_keys": [asyncssh.generate_private_key("ssh-ed25519")],
            "authorized_client_keys": str(authorized),
            "process_factory": self.run,
            "encoding": None,
            "agent_forwarding": False,
            "x11_forwarding": False,
        }

    @property
    def key(self):
        return self.options["server_host_keys"][0]

    async def run(self, process):
        task = asyncio.current_task()
        self.commands.add(task)
        try:
            if self.host_pty and process.get_terminal_type():
                await run_pty_command(self.root, self.env, process)
            else:
                await run_command(self.root, self.env, process)
        finally:
            self.commands.discard(task)

    async def start(self):
        self.listener = await asyncssh.listen(LOOPBACK, self.port, **self.options)
        self.port = self.listener.get_port()
        self.state.write_text("online\n", encoding="utf-8")

    async def stop(self):
        listener, self.listener = self.listener, None
        if listener:
            listener.close()
        connections = list(self.connections)
        for connection in connections:
            connection.abort()
        await asyncio.gather(*(connection.wait_closed() for connection in connections))
        if listener:
            await listener.wait_closed()
        await asyncio.gather(*self.commands, return_exceptions=True)
        self.state.write_text("offline\n", encoding="utf-8")

    async def update(self):
        if self.offline.exists():
            if self.listener:
                await self.stop()
        elif not self.listener:
            await self.start()


async def serve(directory, allow_override, allow_git_origin, allow_git_write, host_pty, tmux_fixture):
    directory.mkdir(parents=True, exist_ok=True, mode=0o700)
    if any(directory.iterdir()):
        raise ValueError("The fixture directory must be new or empty")
    client = asyncssh.generate_private_key("ssh-ed25519")
    key = directory / "identity"
    with os.fdopen(os.open(key, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "wb") as private:
        private.write(client.export_private_key())
    authorized = directory / "authorized_keys"
    authorized.write_bytes(client.export_public_key())
    known = directory / "known_hosts"
    config = directory / "ssh_config"
    shim = directory / "bin"
    shim.mkdir()
    real_ssh = shutil.which("ssh")
    if not real_ssh:
        raise RuntimeError("This fixture needs the system OpenSSH client")
    launcher = shim / "ssh"
    launcher.write_text(
        f'#!/bin/sh\nexec {shlex.quote(real_ssh)} -F {shlex.quote(str(config))} "$@"\n',
        encoding="utf-8",
    )
    launcher.chmod(0o700)
    if tmux_fixture:
        double = shim / "tmux"
        double.symlink_to(Path(__file__).resolve().with_name("tmux-fixture.py"))

    metadata = {"path": str(shim), "remotePort": REMOTE_PORT, "hosts": {}}
    known_keys = []
    configs = []
    hosts = []
    stopped = asyncio.Event()
    loop = asyncio.get_running_loop()
    for sig in (signal.SIGINT, signal.SIGTERM):
        loop.add_signal_handler(sig, stopped.set)

    async with contextlib.AsyncExitStack() as stack:
        if allow_git_origin:
            _, origin_root, origin_env = create_repo(directory, "origin")
            origin_key = asyncssh.generate_private_key("ssh-ed25519")

            async def git_origin(process):
                # Accept only these literal Git commands and only the fresh fixture repo.
                allowed = {"git-upload-pack 'lynx-origin.git'": "git-upload-pack"}
                if allow_git_write:
                    allowed["git-receive-pack 'lynx-origin.git'"] = "git-receive-pack"
                service = allowed.get(process.command)
                if service is None:
                    process.exit(1)
                    return
                command = f"exec {service} " + shlex.quote(str(origin_root))
                await run_command(origin_root, origin_env, process, command)

            origin = await asyncssh.listen(
                LOOPBACK,
                0,
                server_host_keys=[origin_key],
                authorized_client_keys=str(authorized),
                process_factory=git_origin,
                encoding=None,
                agent_forwarding=False,
                x11_forwarding=False,
            )
            await stack.enter_async_context(origin)
            origin_alias = "lynx-fixture-origin"
            metadata["gitOrigin"] = {
                "url": f"fixture@{origin_alias}:lynx-origin.git",
                "root": str(origin_root),
                "writable": allow_git_write,
            }
            known_keys.append(origin_alias.encode() + b" " + origin_key.export_public_key())
            configs.append(
                f"Host {origin_alias}\n"
                f"  HostName {LOOPBACK}\n"
                f"  User fixture\n"
                f"  Port {origin.get_port()}\n"
                f"  HostKeyAlias {origin_alias}\n"
                f"  UserKnownHostsFile {ssh_path(known)}\n"
                f"  GlobalKnownHostsFile {os.devnull}\n"
                f"  IdentityFile {ssh_path(key)}\n"
                f"  IdentitiesOnly yes\n"
            )

        def cleanup_terminal_doubles():
            for pidfile in directory.glob("*/home/.lynx-tmux-fixture/*/pid"):
                with contextlib.suppress(ValueError, OSError):
                    os.killpg(int(pidfile.read_text(encoding="ascii")), signal.SIGTERM)
                pidfile.unlink(missing_ok=True)

        if tmux_fixture:
            stack.callback(cleanup_terminal_doubles)
        for name in ("alpha", "beta"):
            home, root, env = create_repo(directory, name)
            if allow_git_origin or tmux_fixture:
                env["PATH"] = os.pathsep.join((str(shim), env["PATH"]))
            if allow_git_write:
                # Test account identity, not the operator's regular Git config.
                config_path = home / ".gitconfig"
                config_path.write_text(
                    f"[user]\n\tname = SSH Fixture {name}\n\temail = {name}@example.invalid\n",
                    encoding="utf-8",
                )
                env["GIT_CONFIG_GLOBAL"] = str(config_path)
            http = await asyncio.start_server(functools.partial(http_response, name), LOOPBACK, 0)
            await stack.enter_async_context(http)
            host = FixtureHost(
                directory, name, http.sockets[0].getsockname()[1], root, env, authorized,
                allow_override, host_pty,
            )
            hosts.append(host)
            stack.push_async_callback(host.stop)
            await host.start()

            alias = f"lynx-fixture-{name}"
            known_keys.append(alias.encode() + b" " + host.key.export_public_key())
            configs.append(
                f"Host {alias}\n"
                f"  HostName {LOOPBACK}\n"
                f"  User fixture\n"
                f"  Port {host.port}\n"
                f"  HostKeyAlias {alias}\n"
                f"  UserKnownHostsFile {ssh_path(known)}\n"
                f"  GlobalKnownHostsFile {os.devnull}\n"
                f"  IdentityFile {ssh_path(key)}\n"
                f"  IdentitiesOnly yes\n"
            )
            metadata["hosts"][name] = {
                "alias": alias,
                "root": str(root),
                "home": str(home),
                "sshPort": host.port,
            }

        known.write_bytes(b"".join(known_keys))
        configs.append(f"Host *\n  HostName {LOOPBACK}\n  Port 1\n")
        config.write_text("\n".join(configs), encoding="utf-8")
        record = json.dumps(metadata)
        (directory / "fixture.json").write_text(record + "\n", encoding="utf-8")
        print(record, flush=True)
        while not stopped.is_set():
            for host in hosts:
                await host.update()
            with contextlib.suppress(TimeoutError):
                await asyncio.wait_for(stopped.wait(), timeout=0.05)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dir", type=Path, required=True, help="New or empty disposable directory")
    parser.add_argument(
        "--allow-dev-servers",
        action="store_true",
        help="Forward the test port to local Vite ports named in per-host .forward files",
    )
    parser.add_argument(
        "--allow-git-origin",
        action="store_true",
        help="Start an authenticated read-only SSH Git origin for bootstrap tests",
    )
    parser.add_argument(
        "--allow-git-write",
        action="store_true",
        help="Enable test-only pushes to the disposable SSH origin (implies --allow-git-origin)",
    )
    parser.add_argument(
        "--host-pty",
        action="store_true",
        help="Allocate an OS PTY on fixture hosts when requested by SSH (Unix-only tests)",
    )
    parser.add_argument(
        "--tmux-fixture",
        action="store_true",
        help="Use the test-only tmux double for sandboxed terminal reconnect tests",
    )
    args = parser.parse_args()
    asyncio.run(serve(
        args.dir.resolve(), args.allow_dev_servers,
        args.allow_git_origin or args.allow_git_write, args.allow_git_write, args.host_pty,
        args.tmux_fixture,
    ))
