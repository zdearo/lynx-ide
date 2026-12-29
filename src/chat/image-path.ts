/**
 * The file of the worktree an image of a reply points at. Anything else is null: a reply must not
 * make the app fetch from the network or read outside the worktree.
 */
export function worktreeImagePath(worktree: string, source: string) {
  let path: string;
  try {
    path = decodeURIComponent(source);
  } catch {
    return null;
  }
  if (path.startsWith(`${worktree}/`)) path = path.slice(worktree.length + 1);
  if (!path || path.startsWith("/") || /^[a-z][a-z0-9+.-]*:/i.test(path))
    return null;
  return path.replace(/^\.\//, "");
}
