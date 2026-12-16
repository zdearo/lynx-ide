import { expect, it } from "vitest";
import { emulatorScreenRect, snapToPhysicalPixel } from "./emulator-screen";

it("centers the display in portrait and landscape without stretching", () => {
  expect(emulatorScreenRect(400, 600, 720, 1440)).toEqual({
    x: 50,
    y: 0,
    width: 300,
    height: 600,
  });
  expect(emulatorScreenRect(400, 600, 1440, 720)).toEqual({
    x: 0,
    y: 200,
    width: 400,
    height: 200,
  });
  expect(emulatorScreenRect(0, 600, 720, 1440).width).toBe(0);
  expect(snapToPhysicalPixel(20.52, 1.5) * 1.5).toBe(31);
});
