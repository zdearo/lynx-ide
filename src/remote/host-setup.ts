import type { HostSetupPackage, HostSetupReport } from "@/bindings";

export const hostSetupPackages = [
  "git",
  "gh",
] as const satisfies readonly HostSetupPackage[];

/** Git is required; the GitHub CLI is optional, so only it gates readiness. */
export const isHostReady = (report: HostSetupReport) => report.git === "ready";

export const missingHostPackages = (report: HostSetupReport) =>
  hostSetupPackages.filter(
    (tool) => report[tool] === "missing" || report[tool] === "outdated",
  );

export const canInstallHostPackages = (report: HostSetupReport) =>
  report.manager !== null && report.privilege !== "manual";

export function hostSetupManualCommand(report: HostSetupReport) {
  const packages = missingHostPackages(report);
  if (!packages.length || !report.manager) return null;
  const tokens = packages.join(" ");
  switch (report.manager) {
    case "apt":
      return `apt-get update && apt-get install ${tokens}`;
    case "dnf":
    case "yum":
      return `${report.manager} install ${tokens}`;
    case "pacman":
      return `pacman -S --needed ${tokens}`;
    case "zypper":
      return `zypper install ${tokens}`;
    case "apk":
      return `apk update && apk add ${tokens}`;
  }
}
