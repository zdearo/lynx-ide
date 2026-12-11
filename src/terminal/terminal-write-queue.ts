/**
 * Replay pieces are written one per scheduled frame, each after the previous piece was parsed.
 * A live write with nothing queued ahead of it goes to the terminal at once, even while an
 * earlier write is still being parsed: the terminal keeps write order and slices parsing itself.
 * Live writes queued behind a replay wait until that replay has been parsed, then go out back to back.
 */

export type WriteData = string | Uint8Array;

interface Pending {
  data: WriteData;
  done?: () => void;
  replay: boolean;
}

export class TerminalWriteQueue {
  private readonly pending: Pending[] = [];
  private replayInFlight = false;
  private scheduled = false;
  private cancelRun: (() => void) | null = null;

  constructor(
    /** Writes to the terminal; `done` is called once the terminal has parsed the data. */
    private readonly write: (data: WriteData, done: () => void) => void,
    /** Paces the replay pieces; live writes are not paced. */
    private readonly scheduleReplay: (
      run: () => void,
    ) => () => void = nextTerminalWriteFrame,
  ) {}

  push(data: WriteData, done?: () => void, replay = false): void {
    if (!replay && this.pending.length === 0 && !this.replayInFlight) {
      this.writeLive({ data, done, replay: false });
      return;
    }
    this.pending.push({ data, done, replay });
    this.kick();
  }

  /** Drops the writes that have not started. The one in progress finishes. */
  clear(): void {
    this.pending.length = 0;
    if (this.scheduled) {
      this.cancelRun?.();
      this.scheduled = false;
    }
  }

  private kick(): void {
    if (this.scheduled || this.replayInFlight) return;
    const head = this.pending[0];
    if (!head) return;
    if (!head.replay) {
      this.flushLive();
      return;
    }
    this.scheduled = true;
    this.cancelRun = this.scheduleReplay(() => {
      this.scheduled = false;
      this.pumpReplay();
    });
  }

  private flushLive(): void {
    let item = this.pending[0];
    while (item && !item.replay && !this.replayInFlight) {
      this.pending.shift();
      this.writeLive(item);
      item = this.pending[0];
    }
    this.kick();
  }

  private pumpReplay(): void {
    if (this.replayInFlight) return;
    const next = this.pending[0];
    if (!next) return;
    if (!next.replay) {
      this.flushLive();
      return;
    }
    this.pending.shift();
    this.replayInFlight = true;
    this.write(next.data, () => {
      this.replayInFlight = false;
      next.done?.();
      this.kick();
    });
  }

  private writeLive(item: Pending): void {
    this.write(item.data, () => item.done?.());
  }
}

export function nextTerminalWriteFrame(run: () => void): () => void {
  const frame = requestAnimationFrame(run);
  return () => cancelAnimationFrame(frame);
}
