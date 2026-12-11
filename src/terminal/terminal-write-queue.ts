/**
 * Writes one ordered batch per frame after the terminal parses the previous batch.
 * Live bytes already waiting in this terminal's queue can share a write.
 */

export type WriteData = string | Uint8Array;

const MAX_LIVE_BATCH_BYTES = 64 * 1024;

interface Pending {
  data: WriteData;
  done?: () => void;
  replay: boolean;
}

export class TerminalWriteQueue {
  private readonly pending: Pending[] = [];
  private busy = false;
  private scheduled = false;
  private cancelRun: (() => void) | null = null;

  constructor(
    /** Writes to the terminal; `done` is called once the terminal has parsed the data. */
    private readonly write: (data: WriteData, done: () => void) => void,
    private readonly schedule: (
      run: () => void,
    ) => () => void = nextTerminalWriteFrame,
    private readonly scheduleReplay = schedule,
  ) {}

  push(data: WriteData, done?: () => void, replay = false): void {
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
    if (this.scheduled || this.busy || this.pending.length === 0) return;
    this.scheduled = true;
    const schedule = this.pending[0].replay
      ? this.scheduleReplay
      : this.schedule;
    this.cancelRun = schedule(() => {
      this.scheduled = false;
      this.pump();
    });
  }

  private takeNext(): Pending | undefined {
    const next = this.pending.shift();
    if (!next || next.replay || next.done || !(next.data instanceof Uint8Array))
      return next;

    let size = next.data.byteLength;
    let chunks: Uint8Array[] | undefined;
    for (const item of this.pending) {
      if (
        item.replay ||
        item.done ||
        !(item.data instanceof Uint8Array) ||
        size + item.data.byteLength > MAX_LIVE_BATCH_BYTES
      ) {
        break;
      }
      (chunks ??= [next.data]).push(item.data);
      size += item.data.byteLength;
    }
    if (!chunks) return next;

    const data = new Uint8Array(size);
    let offset = 0;
    for (const chunk of chunks) {
      data.set(chunk, offset);
      offset += chunk.byteLength;
    }
    this.pending.splice(0, chunks.length - 1);
    return { data, replay: false };
  }

  private pump(): void {
    if (this.busy) return;
    const next = this.takeNext();
    if (!next) return;
    this.busy = true;
    this.write(next.data, () => {
      this.busy = false;
      next.done?.();
      this.kick();
    });
  }
}

export function nextTerminalWriteFrame(run: () => void): () => void {
  const frame = requestAnimationFrame(run);
  return () => cancelAnimationFrame(frame);
}
