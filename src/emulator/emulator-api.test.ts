import { afterEach, expect, it, vi } from "vitest";
import { emulatorApi, setEmulatorApi } from "./emulator-api";

const frame = vi.hoisted(() => vi.fn());
const input = vi.hoisted(() => vi.fn());
vi.mock("@/bindings", () => ({
  commands: { emulatorFrame: frame, emulatorInput: input },
  events: {},
}));

afterEach(() => {
  setEmulatorApi(null);
  frame.mockReset();
  input.mockReset();
  vi.useRealTimers();
});

it("reads PNG and JPEG frames, retaining the cursor across empty and malformed responses", async () => {
  vi.useFakeTimers();
  const png = Uint8Array.of(
    1,
    1,
    0,
    0,
    137,
    80,
    78,
    71,
    13,
    10,
    26,
    10,
    0,
    0,
    0,
    13,
    73,
    72,
    68,
    82,
    0,
    0,
    2,
    208,
    0,
    0,
    5,
    0,
  );
  const jpeg = [
    2, 1, 0, 0, 255, 216, 255, 192, 0, 11, 8, 1, 64, 0, 180, 1, 1, 17, 0, 255,
    217,
  ];
  for (const data of [png.buffer, [], [4, 0, 0, 0, 255], jpeg]) {
    frame.mockResolvedValueOnce({ status: "ok", data });
  }
  frame.mockResolvedValue({ status: "ok", data: [] });
  const onFrame = vi.fn();
  const stop = await emulatorApi.startFrameStream("android", { onFrame });
  await vi.advanceTimersByTimeAsync(1000);
  stop();
  expect(onFrame).toHaveBeenCalledTimes(2);
  expect(onFrame.mock.calls[0][0]).toMatchObject({
    seq: 257,
    width: 720,
    height: 1280,
    mimeType: "image/png",
  });
  expect(onFrame.mock.calls[1][0]).toMatchObject({
    seq: 258,
    width: 180,
    height: 320,
    mimeType: "image/jpeg",
  });
  expect(frame.mock.calls.slice(0, 5).map(([, cursor]) => cursor)).toEqual([
    0, 257, 257, 257, 258,
  ]);
  const calls = frame.mock.calls.length;
  await vi.advanceTimersByTimeAsync(1000);
  expect(frame).toHaveBeenCalledTimes(calls);
});

it("ignores an outstanding frame after a card is hidden", async () => {
  let finish!: (response: unknown) => void;
  frame.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  const onError = vi.fn();
  const stop = await emulatorApi.startFrameStream("old", {
    onFrame: vi.fn(),
    onError,
  });
  stop();
  finish({
    status: "error",
    error: { kind: "emulator", message: "stream closed" },
  });
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(onError).not.toHaveBeenCalled();
});

it("sends flat keyboard, rotation and normalized touch commands for the chosen session", async () => {
  input.mockResolvedValue({ status: "ok", data: null });
  await emulatorApi.sendKey("A", { key: "Enter", code: "Enter", shift: true });
  await emulatorApi.rotateSession("B", 90);
  const points = [
    { phase: "begin", x: 0.25, y: 0.8 },
    { phase: "end", x: 0.25, y: 0.8 },
  ] as const;
  await emulatorApi.sendTouch("A", [...points]);
  expect(input.mock.calls).toEqual([
    [
      "A",
      {
        kind: "key",
        key: "Enter",
        code: "Enter",
        shift: true,
        control: null,
        alt: null,
        meta: null,
      },
    ],
    ["B", { kind: "rotate", rotation: 90 }],
    ["A", { kind: "touch", points }],
  ]);
});

it("sends a drag in order, keeping only the latest queued motion", async () => {
  let release!: (result: unknown) => void;
  input.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        release = resolve;
      }),
  );
  input.mockResolvedValue({ status: "ok", data: null });
  const gesture = (["begin", "move", "move", "end"] as const).map((phase, i) =>
    emulatorApi.sendTouch("android", [{ phase, x: i / 4, y: 0.5 }]),
  );
  expect(input).toHaveBeenCalledTimes(1);
  release({ status: "ok", data: null });
  await Promise.all(gesture);
  expect(input.mock.calls.map(([, event]) => event.points[0])).toEqual([
    { phase: "begin", x: 0, y: 0.5 },
    { phase: "move", x: 0.5, y: 0.5 },
    { phase: "end", x: 0.75, y: 0.5 },
  ]);
});
