import { commands, type PerformanceStatus } from "@/bindings";

const INTERVAL_MS = 250;
let probe: { generation: number; stop: () => void } | undefined;

export function syncPerformanceProbe(status: PerformanceStatus) {
  if (status.active && probe?.generation === status.generation) return;
  probe?.stop();
  probe = undefined;
  if (!status.active) return;

  let deadline = performance.now() + INTERVAL_MS;
  let timer: number;
  function sample() {
    const now = performance.now();
    const delay = Math.round(now - deadline);
    if (document.visibilityState === "visible" && delay >= 50) {
      void commands
        .performanceUiDelay(status.generation, delay)
        .catch(() => {});
    }
    deadline = now + INTERVAL_MS;
    timer = window.setTimeout(sample, INTERVAL_MS);
  }

  function reset() {
    window.clearTimeout(timer);
    if (document.visibilityState === "visible") {
      deadline = performance.now() + INTERVAL_MS;
      timer = window.setTimeout(sample, INTERVAL_MS);
    }
  }

  document.addEventListener("visibilitychange", reset);
  reset();
  probe = {
    generation: status.generation,
    stop() {
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", reset);
    },
  };
}
