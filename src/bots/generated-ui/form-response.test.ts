import { describe, expect, it } from "vitest";

import {
  formResponseText,
  runExclusive,
} from "@/bots/generated-ui/form-response";
import { copy } from "@/ui-copy";

describe("formResponseText", () => {
  it("writes the title, then one line per field with the chosen values", () => {
    expect(
      formResponseText("Detalhes", [
        { label: "Canais", values: ["Email", "Chat"] },
        { label: "Prazo", values: ["Sexta"] },
      ]),
    ).toBe("Detalhes\nCanais: Email, Chat\nPrazo: Sexta");
  });

  it("marks a field with no answer, so the bot reads that nothing was chosen", () => {
    expect(formResponseText(undefined, [{ label: "Obs", values: [] }])).toBe(
      `Obs: ${copy.bots.generatedUi.noAnswer}`,
    );
  });
});

describe("runExclusive", () => {
  it("runs the task and returns its result", async () => {
    const gate = { current: false };
    await expect(runExclusive(gate, async () => "done")).resolves.toBe("done");
    expect(gate.current).toBe(false);
  });

  it("drops a call made while another is pending, so a double click sends once", async () => {
    const gate = { current: false };
    let release: () => void = () => undefined;
    let runs = 0;
    const first = runExclusive(gate, () => {
      runs += 1;
      return new Promise<void>((resolve) => {
        release = resolve;
      });
    });
    const second = await runExclusive(gate, async () => {
      runs += 1;
    });
    expect(second).toBe("busy");
    release();
    await first;
    expect(runs).toBe(1);
    expect(gate.current).toBe(false);
  });

  it("frees the gate when the task fails, so the person can try again", async () => {
    const gate = { current: false };
    await expect(
      runExclusive(gate, async () => {
        throw new Error("offline");
      }),
    ).rejects.toThrow("offline");
    expect(gate.current).toBe(false);
    await expect(runExclusive(gate, async () => "retried")).resolves.toBe(
      "retried",
    );
  });
});
