import { describe, expect, it } from "vitest";

import { createConversationScroll } from "@/bots/conversation-scroll";

function createViewport() {
  let top = 0;
  return {
    scrollHeight: 800,
    clientHeight: 300,
    writes: [] as number[],
    get scrollTop() {
      return top;
    },
    set scrollTop(value: number) {
      top = Math.max(0, Math.min(value, this.scrollHeight - this.clientHeight));
      this.writes.push(top);
    },
  };
}

describe("local chat follow", () => {
  it("follows growth and size changes without scrolling a canvas ancestor", () => {
    const canvas = { scrollLeft: 65, scrollTop: 90 };
    const viewport = createViewport();
    const scroll = createConversationScroll();
    scroll.revealed(viewport);
    expect(viewport.scrollTop).toBe(500);

    viewport.scrollHeight += 200;
    scroll.resized(viewport);
    expect(viewport.scrollTop).toBe(700);
    viewport.clientHeight -= 200;
    scroll.resized(viewport);
    expect(viewport.scrollTop).toBe(900);

    expect(canvas).toEqual({ scrollLeft: 65, scrollTop: 90 });
  });

  it("doesn't mistake a delayed programmatic scroll event for reading older messages", () => {
    const viewport = createViewport();
    const scroll = createConversationScroll();
    scroll.revealed(viewport);
    viewport.scrollHeight += 200;
    scroll.resized(viewport);
    viewport.scrollHeight += 200;
    scroll.scrolled(viewport);
    scroll.resized(viewport);
    expect(viewport.scrollTop).toBe(900);
  });

  it("never pulls the reader back after scrolling up, even if resize runs first", () => {
    const viewport = createViewport();
    const scroll = createConversationScroll();
    scroll.revealed(viewport);
    viewport.scrollTop = 100;
    viewport.scrollHeight += 300;
    scroll.resized(viewport);
    scroll.scrolled(viewport);
    viewport.scrollHeight += 300;
    scroll.resized(viewport);
    expect(viewport.scrollTop).toBe(100);
  });

  it("resumes following if text grows again before the scroll-to-bottom event", () => {
    const viewport = createViewport();
    const scroll = createConversationScroll();
    scroll.revealed(viewport);
    viewport.scrollTop = 100;
    scroll.scrolled(viewport);
    viewport.scrollTop = 500;
    viewport.scrollHeight += 350;
    scroll.scrolled(viewport);
    scroll.resized(viewport);
    expect(viewport.scrollTop).toBe(850);
  });

  it("restores the reading position when an off-screen node becomes visible", () => {
    const viewport = createViewport();
    const scroll = createConversationScroll();
    scroll.revealed(viewport);
    viewport.scrollTop = 150;
    scroll.scrolled(viewport);

    viewport.clientHeight = 0;
    viewport.scrollTop = 0;
    scroll.scrolled(viewport);
    scroll.resized(viewport);
    viewport.scrollHeight = 1_300;
    viewport.clientHeight = 300;
    scroll.revealed(viewport);
    expect(viewport.scrollTop).toBe(150);

    scroll.follow(viewport); // Sending shows the new answer.
    expect(viewport.scrollTop).toBe(1_000);
  });

  it("starts following at the latest content when the composer sends off-screen", () => {
    const viewport = createViewport();
    const scroll = createConversationScroll();
    scroll.revealed(viewport);
    viewport.scrollTop = 125;
    scroll.scrolled(viewport);

    viewport.clientHeight = 0;
    scroll.follow(viewport);
    expect(viewport.scrollTop).toBe(125);
    viewport.clientHeight = 300;
    viewport.scrollHeight = 1_000;
    scroll.revealed(viewport);
    expect(viewport.scrollTop).toBe(700);
  });
});
