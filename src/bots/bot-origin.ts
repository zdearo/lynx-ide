/**
 * The sessions a bot's turns run under, as the backend names them: `bot:<bot>:<thread>` for a thread, and
 * `bot:<bot>:ch-<channel>` for a bot's turns in a channel. The two namespaces never meet: a thread id is the 32 hex
 * digits the backend gives, so no thread can be named `ch-...`.
 */
const SLUG = /^[a-z0-9][a-z0-9-]*$/;
const THREAD = /^[0-9a-f]{32}$/;

/** The origin of one thread of a bot, or null when either id is not one the backend gives. */
export function threadOrigin(bot: string, thread: string): string | null {
  return SLUG.test(bot) && THREAD.test(thread) ? `bot:${bot}:${thread}` : null;
}

/** The origin of one bot's turns in a channel, or null when an id is not a slug. */
export function channelOriginOf(bot: string, channel: string): string | null {
  return SLUG.test(bot) && SLUG.test(channel)
    ? `bot:${bot}:ch-${channel}`
    : null;
}

/** The origins of a channel: one per distinct member bot, in the order the channel lists them. */
export function channelOriginsOf(
  channel: string,
  members: readonly string[],
): string[] {
  const origins = new Set<string>();
  for (const bot of members) {
    const origin = channelOriginOf(bot, channel);
    if (origin !== null) origins.add(origin);
  }
  return [...origins];
}
