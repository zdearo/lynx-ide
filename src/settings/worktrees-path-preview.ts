/** Example matches WorkspaceService: configuredRoot/repo/branch, or next to a repo in repo-worktrees. */
export function worktreesPathPreview(
  root: string,
  home: string | null,
  windows: boolean,
): string | null {
  const directory = root.trim();
  const sep = windows ? "\\" : "/";
  const repo = "lynx-ide";
  const branch = "my-feature";
  const trimTrailing = (value: string) =>
    value.replace(windows ? /[\\/]+$/ : /\/+$/, "");

  if (!directory) return ["…", `${repo}-worktrees`, branch].join(sep);

  const homeRelative =
    directory === "~" ||
    directory.startsWith("~/") ||
    directory.startsWith("~\\");
  if (homeRelative) {
    const rest = directory.slice(2);
    const homeRoot = trimTrailing(home ?? "~");
    const relative = trimTrailing(rest);
    return [homeRoot, ...(relative ? [relative] : []), repo, branch].join(sep);
  }

  const absolute = windows
    ? /^(?:[A-Za-z]:[\\/]|[\\/]{2}[^\\/]+[\\/][^\\/]+)/.test(directory)
    : directory.startsWith("/");
  if (!absolute) return null;
  return [trimTrailing(directory), repo, branch].join(sep);
}
