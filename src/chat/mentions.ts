/** The `@word` being written right before the cursor. */
export function mentionAt(text: string, cursor: number) {
  const found = /(?:^|\s)@([^\s@]*)$/.exec(text.slice(0, cursor));
  if (!found) return null;
  const query = found[1]!;
  return { start: cursor - query.length - 1, query };
}

/** The text with that word replaced by the file, and where the cursor goes. */
export function mention(
  text: string,
  at: { start: number; query: string },
  path: string,
) {
  const put = `@${path} `;
  return {
    text:
      text.slice(0, at.start) +
      put +
      text.slice(at.start + at.query.length + 1),
    cursor: at.start + put.length,
  };
}
