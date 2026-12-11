"""Drive the real Lynx Server on an authenticated, disposable SSH fixture."""

import hashlib
import json
import os
from pathlib import Path
import platform
import shlex
import struct
import subprocess
import uuid

ROOT = Path(__file__).resolve().parents[2]
INSTALLER = ROOT / "src-tauri/src/remote/server_install.sh"
PROTOCOL_VERSION = 3


class Server:
    def __init__(self, metadata, host):
        assets = ROOT / "src-tauri/remote-server-assets"
        binary = assets / f"{platform.machine()}-unknown-linux-musl"
        content = binary.read_bytes()
        version = subprocess.check_output([binary, "--version"], text=True).strip().split()[1]
        digest = hashlib.sha256(content).hexdigest()
        ssh = [str(Path(metadata["path"]) / "ssh"), "-T", "-oBatchMode=yes",
               "-oStrictHostKeyChecking=yes", "-oClearAllForwardings=yes",
               "-oForwardAgent=no", "-oForwardX11=no", "--", host]
        deploy = shlex.join(["sh", "-c", INSTALLER.read_text(), "lynx-fixture",
                             "home", f"{version}-{digest}", digest, "", "upload", version])
        env = {key: value for key, value in os.environ.items()
               if key in ("PATH", "HOME", "USER", "LANG", "LC_ALL")}
        path = subprocess.check_output(ssh + [deploy], input=content, env=env, timeout=30).decode().strip()
        self.child = subprocess.Popen(ssh + [shlex.join([path, "--stdio"])],
                                      stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env)
        self.seq = 0
        self.ack = 0
        hello = {"channel": 0, "seq": 0, "ack": 0, "body": {"type": "hello", "data": {"version": PROTOCOL_VERSION}}}
        self.write(hello)
        answer = self.read()
        uuid.UUID(answer["body"]["data"].pop("journal"))
        assert answer == hello

    def write(self, frame):
        payload = json.dumps(frame).encode("utf-8")
        self.child.stdin.write(struct.pack(">I", len(payload)) + payload)
        self.child.stdin.flush()

    def read(self):
        prefix = self.child.stdout.read(4)
        assert len(prefix) == 4, "SSH server closed before sending a frame"
        return json.loads(self.child.stdout.read(struct.unpack(">I", prefix)[0]))

    def call(self, request):
        self.seq += 1
        self.write({"channel": self.seq, "seq": self.seq, "ack": self.ack,
                    "body": {"type": "request", "data": {"id": str(uuid.uuid4()), "request": request}}})
        frame = self.read()
        assert frame["channel"] == self.seq and frame["ack"] == self.seq, frame
        self.ack = frame["seq"]
        assert frame["body"]["type"] == "response", frame
        return frame["body"]["data"]

    def close(self):
        self.child.stdin.close()
        self.child.wait(timeout=15)
        self.child.stdout.close()
