import { requestSurfaceInput } from "./surface-ipc";
import type { SurfaceInput } from "./surface-types";

const MAX_QUEUE = 128;

interface QueuedInput {
  page: number;
  input: SurfaceInput;
}

/**
 * Sends input in order with at most one invoke in flight. Consecutive mouse moves coalesce,
 * and when the queue is full only redundant motion and wheel entries are dropped.
 */
export class SurfaceInputQueue {
  private items: QueuedInput[] = [];
  private sending = false;
  private closed = false;

  enqueue(page: number, input: SurfaceInput): void {
    if (this.closed) return;
    const last = this.items[this.items.length - 1];
    if (
      last &&
      last.page === page &&
      input.kind === "mouseMove" &&
      last.input.kind === "mouseMove"
    ) {
      last.input = input;
    } else if (
      this.items.length >= MAX_QUEUE &&
      (input.kind === "mouseMove" || input.kind === "wheel")
    ) {
      return;
    } else {
      if (this.items.length >= MAX_QUEUE) this.dropRedundant();
      this.items.push({ page, input });
    }
    void this.drain();
  }

  /** Stops accepting input; whatever is already queued still drains in order. */
  close(): void {
    this.closed = true;
    void this.drain();
  }

  private dropRedundant(): void {
    const index = this.items.findIndex(
      (item) => item.input.kind === "mouseMove" || item.input.kind === "wheel",
    );
    if (index !== -1) this.items.splice(index, 1);
  }

  private async drain(): Promise<void> {
    if (this.sending) return;
    this.sending = true;
    try {
      while (this.items.length > 0) {
        const next = this.items.shift();
        if (!next) break;
        try {
          await requestSurfaceInput(next.page, next.input);
        } catch {
          // Input for a page that closed is dropped; the next event still goes through.
        }
      }
    } finally {
      this.sending = false;
      if (!this.closed && this.items.length > 0) void this.drain();
    }
  }
}
