/**
 * The highest attachment generation this window has accepted for each session. Attach commands
 * can resolve after a newer mount (or a window transfer and return) has already attached the
 * same session; a late snapshot with an older origin generation is dropped instead of taking
 * the screen back. A newer generation always wins.
 */
export class TerminalGenerations {
  private readonly latest = new Map<string, number>();

  accept(sessionId: string, generation: number): boolean {
    const previous = this.latest.get(sessionId);
    if (previous !== undefined && generation < previous) return false;
    this.latest.set(sessionId, generation);
    return true;
  }

  current(sessionId: string): number | undefined {
    return this.latest.get(sessionId);
  }

  forget(sessionId: string): void {
    this.latest.delete(sessionId);
  }

  retain(liveIds: ReadonlySet<string>): void {
    for (const id of this.latest.keys()) {
      if (!liveIds.has(id)) this.latest.delete(id);
    }
  }
}

export function snapshotGeneration(snapshot: { generation?: number }): number {
  return typeof snapshot.generation === "number" ? snapshot.generation : 0;
}

export const terminalGenerations = new TerminalGenerations();
