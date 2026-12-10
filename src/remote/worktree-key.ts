/** Opaque identity sent to common IPCs, never a path on this computer. */
export function isSshWorktreeKey(path: string | null | undefined): boolean {
  return path?.startsWith("lynx-ssh:") ?? false;
}
export function isSshProjectId(id: string): boolean {
  return id.startsWith("lynx-ssh-project:");
}
