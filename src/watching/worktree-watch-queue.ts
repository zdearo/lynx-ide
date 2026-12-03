/** Only one request changes the backend's active watch at once; skip intermediate selections. */
export function createWorktreeWatchQueue(
  watch: (path: string | null, isLatest: () => boolean) => Promise<void>,
): (path: string | null) => Promise<void> {
  let latest = 0;
  let idle = Promise.resolve();
  return (path) => {
    const id = ++latest;
    const isLatest = () => id === latest;
    const done = idle.then(() => {
      if (isLatest()) return watch(path, isLatest);
    });
    idle = done.catch(() => undefined);
    return done;
  };
}
