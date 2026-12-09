import { workbenchCopy as copy } from "@/ui-copy/workbench";
import type { WorktreeChoice } from "@/workbench/workbench-domain";

export function WorktreeSelect({
  choices,
  value,
  change,
}: {
  choices: WorktreeChoice[];
  value: string;
  change: (path: string) => void;
}) {
  return (
    <label className="wb-field">
      <span className="wb-kicker">{copy.inputLabel}</span>
      <select
        value={value}
        disabled={!choices.length}
        onChange={(e) => change(e.target.value)}
      >
        {!choices.some(({ path }) => path === value) && (
          <option value="" disabled>
            {copy.noWorktrees}
          </option>
        )}
        {choices.map(({ path, project, branch }) => (
          <option key={path} value={path}>
            {project} / {branch}
          </option>
        ))}
      </select>
    </label>
  );
}
