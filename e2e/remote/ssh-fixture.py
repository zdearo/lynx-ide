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
    def __init__(self, directory, name, http_port, root, env, authorized, allow_override):
        self.offline = directory / f"{name}.offline"
        self.state = directory / f"{name}.state"
        self.connections = set()
        self.commands = set()
        self.listener = None
        self.port = 0
        self.root = root
        self.env = env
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


async def serve(directory, allow_override, allow_git_origin):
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

            async def read_only_git_origin(process):
                # This fixture acts as Git's authenticated download endpoint.
                if process.command != "git-upload-pack 'lynx-origin.git'":
                    process.exit(1)
                    return
                command = "exec git-upload-pack " + shlex.quote(str(origin_root))
                await run_command(origin_root, origin_env, process, command)

            origin = await asyncssh.listen(
                LOOPBACK,
                0,
                server_host_keys=[origin_key],
                authorized_client_keys=str(authorized),
                process_factory=read_only_git_origin,
                encoding=None,
                agent_forwarding=False,
                x11_forwarding=False,
            )
            await stack.enter_async_context(origin)
            origin_alias = "lynx-fixture-origin"
            metadata["gitOrigin"] = {
                "url": f"fixture@{origin_alias}:lynx-origin.git",
                "root": str(origin_root),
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

        for name in ("alpha", "beta"):
            home, root, env = create_repo(directory, name)
            if allow_git_origin:
                env["PATH"] = os.pathsep.join((str(shim), env["PATH"]))
            http = await asyncio.start_server(functools.partial(http_response, name), LOOPBACK, 0)
            await stack.enter_async_context(http)
            host = FixtureHost(
                directory, name, http.sockets[0].getsockname()[1], root, env, authorized,
                allow_override,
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
    args = parser.parse_args()
    asyncio.run(serve(args.dir.resolve(), args.allow_dev_servers, args.allow_git_origin))
