import { commands } from "@/bindings";

/** What "Copy diagnostics" puts on the clipboard. Only states and messages, never a secret. */
export function diagnosticsText(report: {
  version: string;
  alias: string;
  status: string;
  detail?: string | null;
  at: Date;
}) {
  return [
    `Lynx ${report.version}`,
    `Host: ${report.alias}`,
    `State: ${report.status}`,
    `Detail: ${report.detail ?? "none"}`,
    `At: ${report.at.toISOString()}`,
  ].join("\n");
}

export async function copyDiagnostics(
  alias: string,
  status: string,
  detail?: string | null,
) {
  const version = await commands.appInfo().then(
    (info) => info.version,
    () => "unknown",
  );
  await navigator.clipboard.writeText(
    diagnosticsText({ version, alias, status, detail, at: new Date() }),
  );
}
