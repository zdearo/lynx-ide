import { ArrowUpRightIcon } from "@phosphor-icons/react";
import { toast } from "sonner";

import { commands } from "@/bindings";
import { Button } from "@/components/ui/button";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

const text = copy.bots.connections;

export function GitHubLink({ repo, page }: { repo: string; page: string }) {
  const [owner, project] = repo.split("/");
  if (!owner || !project) return null;
  const path =
    page === "settings"
      ? "settings/hooks"
      : `actions/runs/${encodeURIComponent(page)}`;
  const url = `https://github.com/${encodeURIComponent(owner)}/${encodeURIComponent(project)}/${path}`;
  return (
    <Button
      size="xs"
      variant="ghost"
      className="w-fit max-w-full"
      onClick={() =>
        void unwrap(commands.openLink(url)).catch(() =>
          toast.error(text.githubOpenFailed),
        )
      }
    >
      <span className="truncate">
        {page === "settings" ? text.openGitHub : text.openRun}
      </span>
      <ArrowUpRightIcon />
    </Button>
  );
}
