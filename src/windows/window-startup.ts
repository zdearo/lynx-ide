export interface WindowStartupSteps {
  bootstrap: () => Promise<void>;
  loadWorkspace: () => Promise<void>;
  loadConfig: () => Promise<void>;
  loadTerminal: () => Promise<void>;
  markReady: () => Promise<void>;
}

/**
 * Brings a window to the point where its claims may be confirmed. A critical failure (window
 * bootstrap, workspace/config/terminal load, or confirmation) rejects before markReady, so the
 * backend never confirms a half-ready window and can roll it back; the caller shows the error
 * and may call this again to retry.
 */
export async function startWindow(steps: WindowStartupSteps): Promise<void> {
  await steps.bootstrap();
  await Promise.all([
    steps.loadWorkspace(),
    steps.loadConfig(),
    steps.loadTerminal(),
  ]);
  await steps.markReady();
}
