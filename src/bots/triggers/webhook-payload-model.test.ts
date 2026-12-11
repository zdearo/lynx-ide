import { describe, expect, it } from "vitest";

import type { WebhookPayloadConfig } from "@/bindings";
import {
  guidedContextFields,
  parseWebhookSample,
  pathInExampleLabel,
  previewWebhookPayload,
  validWebhookPayload,
  webhookSamplePaths,
} from "@/bots/triggers/webhook-payload-model";

describe("generic webhook payload preview", () => {
  const selection: WebhookPayloadConfig = {
    filters: [
      {
        path: "/deploy/status",
        op: "equals",
        value: { kind: "string", value: "failed" },
      },
      {
        path: "/deploy/target",
        op: "notEquals",
        value: { kind: "string", value: "test" },
      },
      { path: "/deploy/extra", op: "exists", value: null },
    ],
    contextPaths: [
      "/deploy/name",
      "/deploy/missing",
      "/deploy/scalars/0",
      "/deploy/a~1b",
      "/deploy/extra",
      "/deploy/oversize",
    ],
  };
  it("evaluates all filters and returns only bounded selected scalar fields", () => {
    const sample = {
      deploy: {
        status: "failed",
        target: "production",
        name: "api",
        extra: { secret: "missing from context" },
        scalars: [null],
        "a/b": true,
        oversize: "é".repeat(257),
      },
    };
    expect(previewWebhookPayload(sample, selection)).toEqual({
      match: true,
      context: {
        "/deploy/name": "api",
        "/deploy/scalars/0": null,
        "/deploy/a~1b": true,
      },
    });
    for (const patch of [
      { status: "success" },
      { target: "test" },
      { target: undefined },
    ]) {
      expect(
        previewWebhookPayload(
          { deploy: { ...sample.deploy, ...patch } },
          selection,
        ),
      ).toEqual({
        match: false,
        context: {},
      });
    }
    expect(
      previewWebhookPayload(
        {},
        {
          filters: [{ path: "/n", op: "equals", value: { kind: "null" } }],
          contextPaths: [],
        },
      )?.match,
    ).toBe(false);
  });
  it("never coerces operands or resolves inherited and invalid array keys", () => {
    const policy: WebhookPayloadConfig = {
      filters: [
        { path: "/n", op: "equals", value: { kind: "number", value: 1 } },
      ],
      contextPaths: [
        "/constructor/name",
        "/list/length",
        "/list/00",
        "/list/0",
      ],
    };
    expect(previewWebhookPayload({ n: true, list: ["a"] }, policy)?.match).toBe(
      false,
    );
    expect(previewWebhookPayload({ n: "1", list: ["a"] }, policy)?.match).toBe(
      false,
    );
    expect(previewWebhookPayload({ n: 1, list: ["a"] }, policy)).toEqual({
      match: true,
      context: { "/list/0": "a" },
    });
  });
  it("keeps escaped paths lossless and distinguishes browseable containers from scalars", () => {
    const sample = parseWebhookSample(
      '{"root.data":{"empty":{},"a/b":[{"~id":1}]}}',
    )!;
    expect(webhookSamplePaths(sample, false)).toContain("/root.data/empty");
    expect(webhookSamplePaths(sample, true)).toEqual([
      "/root.data/a~1b/0/~0id",
    ]);
    expect(pathInExampleLabel("/root.data/a~1b/0/~0id")).toBe(
      '"root.data".a/b.0.~id',
    );
    expect(parseWebhookSample("[]")).toBeUndefined();
    expect(parseWebhookSample("{")).toBeUndefined();
    expect(
      validWebhookPayload({ ...selection, contextPaths: ["/bad~2"] }),
    ).toBe(false);
    expect(
      validWebhookPayload({
        ...selection,
        contextPaths: ["/duplicate", "/duplicate"],
      }),
    ).toBe(false);
  });
  it("keeps saved selections when an example omits them without duplicating choices", () => {
    const discovered = webhookSamplePaths(
      { deploy: { status: "failed", service: "api", metadata: {} } },
      true,
    );
    expect(
      guidedContextFields(discovered, ["/deploy/version", "/deploy/service"]),
    ).toEqual([
      { path: "/deploy/version", present: false },
      { path: "/deploy/status", present: true },
      { path: "/deploy/service", present: true },
    ]);
  });
});
