"""One SSH relay per registered host, multiplexing private worker journals.

A FIFO wakes the reader after a durable write. It contains no user data and
binds no network socket. A slow desktop consumer stalls only its own run.
"""

from pathlib import Path

_STREAM_LIMIT = 65536
_STREAM_MAX_RUNS = 256
_STREAM_HEARTBEAT = 8
_STREAM_RECOVERY = 30
_STREAM_LEGACY = 0.5


def stream_emit(kind, **fields):
    payload = json.dumps({"type": kind, **fields}, ensure_ascii=False, separators=(",", ":"))
    sys.stdout.buffer.write(payload.encode("utf-8") + b"\n")
    sys.stdout.buffer.flush()


def stream_ack(value):
    if type(value) is not int or not 0 <= value < 2**63:
        reject("Invalid SSH worker event cursor.")
    return value


class StreamRun:
    def __init__(self, key, request, wake_selector):
        self.key = key
        self.ack = stream_ack(request["ack"])
        self.pruned = None
        self.outstanding = None
        self.restore = True
        self.next_scan = 0
        self.folder, self.notifies = worker_event_directory(request)
        self.fd = None
        if self.notifies:
            # Keep this end open for writing too, so missing short-lived writers
            # don't cause selector EOF or race a nonblocking announcement.
            self.fd = os.open(os.path.join(self.folder, "event-wake"),
                              os.O_RDWR | os.O_NONBLOCK | os.O_NOFOLLOW)
            try:
                meta = os.fstat(self.fd)
                if not stat.S_ISFIFO(meta.st_mode) or meta.st_uid != os.getuid() or meta.st_mode & 0o077:
                    reject("The SSH worker notification pipe is not private.")
                wake_selector.register(self.fd, selectors.EVENT_READ, self)
            except BaseException:
                os.close(self.fd)
                self.fd = None
                raise
        self.database = (Path(self.folder) / "events.sqlite3").as_uri() + "?mode=rw"

    def close(self, wake_selector):
        if self.fd is not None:
            wake_selector.unregister(self.fd)
            os.close(self.fd)
            self.fd = None

    def wake(self):
        with contextlib.suppress(BlockingIOError):
            os.read(self.fd, 65536)
        self.next_scan = 0

    def advance(self, ack):
        ack = stream_ack(ack)
        if self.outstanding is None or not self.ack <= ack <= self.outstanding:
            reject("Unexpected SSH worker event acknowledgement.")
        self.outstanding = None
        self.ack = ack
        self.next_scan = 0

    def publish(self, now):
        self.next_scan = now + (_STREAM_RECOVERY if self.notifies else _STREAM_LEGACY)
        try:
            # Short lock wait: one process committing a report must not hold up
            # the other workers subscribed to the same SSH channel.
            with contextlib.closing(sqlite3.connect(self.database, uri=True, timeout=0.02)) as db:
                if self.ack and self.pruned != self.ack:
                    db.execute("DELETE FROM events WHERE id <= ?", (self.ack,))
                    db.commit()
                self.pruned = self.ack
                rows = db.execute(
                    "SELECT id,data FROM events WHERE id > ? ORDER BY id LIMIT 32", (self.ack,)
                ).fetchall()
                events = [{"id": seq, **json.loads(data)} for seq, data in rows]
                latest = None
                if self.restore and not any(item["kind"] == "hook" for item in events):
                    row = db.execute("SELECT payload FROM latest_hook WHERE slot=1").fetchone()
                    latest = json.loads(row[0]) if row else None
        except sqlite3.OperationalError as error:
            if not getattr(error, "sqlite_errorcode", None) in (5, 6) and not str(error).startswith(("database is locked", "database table is locked")):
                raise
            self.next_scan = now + 0.25
            return
        # Even when the first subscription is made before launch, a subsequent
        # journal write will wake this run. Do not acknowledge reads here.
        self.restore = False
        if events or latest is not None:
            self.outstanding = events[-1]["id"] if events else self.ack
            stream_emit("batch", key=self.key, events=events, latestHook=latest)


def run_worker_stream():
    with selectors.DefaultSelector() as watcher:
        watcher.register(sys.stdin.fileno(), selectors.EVENT_READ)
        runs = {}
        active_ids = {}
        incoming = bytearray()

        def drop(key):
            registered = runs.pop(key, None)
            if registered is not None:
                run, subscription = registered
                active_ids.pop(run, None)
                subscription.close(watcher)

        def apply(frame):
            key = frame["key"]
            if not isinstance(key, str) or not re.fullmatch(r"[0-9a-f]{32}", key):
                reject("Invalid SSH worker subscription.")
            kind = frame["type"]
            if kind == "unsubscribe":
                drop(key)
                return
            if kind == "advance":
                if key in runs:
                    runs[key][1].advance(frame["ack"])
                return
            if kind != "subscribe":
                reject("Unknown SSH worker stream control.")
            if key in runs or len(runs) >= _STREAM_MAX_RUNS:
                reject("Too many or duplicate SSH worker subscriptions.")
            run = frame["run"]
            if not isinstance(run, str) or run in active_ids:
                reject("Duplicate SSH worker on this stream.")
            try:
                subscription = StreamRun(key, frame, watcher)
            except (WorkspaceError, ValueError, OSError, KeyError, TypeError) as error:
                stream_emit("rejected", key=key, reason=str(error)[:320])
            else:
                runs[key] = (run, subscription)
                active_ids[run] = key

        stream_emit("ready", version=1)
        heartbeat = time.monotonic() + _STREAM_HEARTBEAT
        try:
            while True:
                now = time.monotonic()
                if now >= heartbeat:
                    stream_emit("heartbeat")
                    heartbeat = now + _STREAM_HEARTBEAT
                deadline = heartbeat
                for key, (_, subscription) in list(runs.items()):
                    if subscription.outstanding is not None:
                        continue
                    if subscription.next_scan <= now:
                        try:
                            subscription.publish(now)
                        except (sqlite3.Error, OSError, ValueError, KeyError, TypeError) as error:
                            drop(key)
                            stream_emit("rejected", key=key, reason=str(error)[:320])
                            continue
                    if subscription.outstanding is None:
                        deadline = min(deadline, subscription.next_scan)
                for event, _ in watcher.select(max(0, deadline - time.monotonic())):
                    if event.data is not None:
                        event.data.wake()
                        continue
                    chunk = os.read(event.fd, _STREAM_LIMIT)
                    if not chunk:
                        return
                    incoming.extend(chunk)
                    while (end := incoming.find(b"\n")) >= 0:
                        if end > _STREAM_LIMIT:
                            reject("SSH worker stream control exceeded the wire limit.")
                        line = bytes(incoming[:end])
                        del incoming[:end + 1]
                        apply(json.loads(line))
                    if len(incoming) > _STREAM_LIMIT:
                        reject("SSH worker stream control exceeded the wire limit.")
        finally:
            for key in list(runs):
                drop(key)
