import type { HostSetupPackage, HostSetupReport } from "@/bindings";

export const hostSetupPackages = [
  "tmux",
  "git",
  "python3",
] as const satisfies readonly HostSetupPackage[];

export const isHostReady = (report: HostSetupReport) =>
  hostSetupPackages.every((tool) => report[tool] === "ready");

export const missingHostPackages = (report: HostSetupReport) =>
  hostSetupPackages.filter(
    (tool) => report[tool] === "missing" || report[tool] === "outdated",
  );

export const canInstallHostPackages = (report: HostSetupReport) =>
  report.manager !== null && report.privilege !== "manual";

export function hostSetupManualCommand(report: HostSetupReport) {
  const packages = missingHostPackages(report);
  if (!packages.length || !report.manager) return null;
  const tokens = packages
    .map((name) =>
      report.manager === "pacman" && name === "python3" ? "python" : name,
    )
    .join(" ");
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
