import { describe, expect, it } from "vitest";

import {
  centeredSquare,
  prepareSidebarIcon,
} from "@/sidebar-icons/square-thumbnail";

describe("square sidebar icons", () => {
  it("takes the center of either orientation without stretching the image", () => {
    expect(centeredSquare(400, 200)).toEqual({ x: 100, y: 0, side: 200 });
    expect(centeredSquare(200, 400)).toEqual({ x: 0, y: 100, side: 200 });
    expect(centeredSquare(144, 144)).toEqual({ x: 0, y: 0, side: 144 });
  });

  it("rejects wrong formats, empty files, and files over 5 MiB before decoding", async () => {
    await expect(
      prepareSidebarIcon(
        new File(["<svg/>"], "pretend.png", { type: "image/png" }),
      ),
    ).rejects.toThrow("Choose a PNG");
    await expect(
      prepareSidebarIcon(new File([], "empty.png", { type: "image/png" })),
    ).rejects.toThrow("couldn't read");
    await expect(
      prepareSidebarIcon(
        new File([new Uint8Array(5 * 1024 * 1024 + 1)], "large.png", {
          type: "image/png",
        }),
      ),
    ).rejects.toThrow("5 MB");
  });
});
