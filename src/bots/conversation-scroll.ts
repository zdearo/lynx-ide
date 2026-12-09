/** Close enough to the bottom that a new reply should still follow. */
const AT_BOTTOM_PX = 32;
const POSITION_EPSILON_PX = 1;

interface ChatViewport {
  scrollTop: number;
  readonly scrollHeight: number;
  readonly clientHeight: number;
}

const bottomOf = (view: ChatViewport) =>
  Math.max(0, view.scrollHeight - view.clientHeight);

/** Keeps follow intent in pixels of the chat viewport, never its ancestors. */
export function createConversationScroll() {
  let following = true;
  let top = 0;
  let bottom = 0;

  const remember = (view: ChatViewport) => {
    top = Math.max(0, view.scrollTop);
    bottom = bottomOf(view);
  };
  const goToBottom = (view: ChatViewport) => {
    view.scrollTop = bottomOf(view);
    remember(view);
  };
  const scrolled = (view: ChatViewport) => {
    // A display:none Team card reports a zero-sized viewport; it did not scroll.
    if (view.clientHeight === 0) return;
    const nextTop = Math.max(0, view.scrollTop);
    const nextBottom = bottomOf(view);
    const movedUp = nextTop < top - POSITION_EPSILON_PX;
    const movedDown = nextTop > top + POSITION_EPSILON_PX;
    // A pending scroll event can arrive after text grew. The old bottom can
    // still be the point the user meant to reach when they moved toward it.
    if (
      nextBottom - nextTop <= AT_BOTTOM_PX ||
      (movedDown && nextTop >= bottom - AT_BOTTOM_PX)
    ) {
      following = true;
    } else if (movedUp) {
      following = false;
    }
    remember(view);
  };

  return {
    scrolled,
    following: () => following,
    restore(view: ChatViewport, position: number) {
      if (view.clientHeight === 0) return;
      following = false;
      view.scrollTop = Math.max(0, Math.min(position, bottomOf(view)));
      remember(view);
    },
    resized(view: ChatViewport) {
      if (view.clientHeight === 0) return;
      // Account for a scroll gesture before its browser event is delivered.
      // Growth alone leaves scrollTop unchanged, so it never disables follow.
      scrolled(view);
      if (following) goToBottom(view);
    },
    /** React can hide a Team log without deleting its reading position. */
    revealed(view: ChatViewport) {
      if (view.clientHeight === 0) return;
      if (following) goToBottom(view);
      else {
        view.scrollTop = Math.min(top, bottomOf(view));
        remember(view);
      }
    },
    follow(view: ChatViewport | null) {
      following = true;
      if (view && view.clientHeight !== 0) goToBottom(view);
    },
  };
}
