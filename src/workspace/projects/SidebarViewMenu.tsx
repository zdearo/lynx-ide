import { FunnelSimpleIcon } from "@phosphor-icons/react";

import { TooltipIconButton } from "@/components/TooltipIconButton";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { copy } from "@/ui-copy";
import { useProjectFilterStore } from "@/workspace/projects/project-filter-store";

import {
  useSidebarViewStore,
  type GroupBy,
  type SortBy,
} from "./sidebar-view-store";

const GROUPS: GroupBy[] = ["project", "status", "none"];
const SORTS: SortBy[] = ["manual", "recent"];

/** How Home lists things. Grouping is about sessions, so only the chat layout offers it. */
export function SidebarViewMenu({ sessions }: { sessions: boolean }) {
  const { group, sort, set } = useSidebarViewStore();
  const { filter, setFilter } = useProjectFilterStore();
  const narrowed = filter === "active";
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <TooltipIconButton
          size="icon-xs"
          label={copy.sessions.view}
          className={narrowed ? "text-live" : undefined}
        >
          <FunnelSimpleIcon />
        </TooltipIconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="min-w-44">
        {sessions && (
          <>
            <DropdownMenuLabel>{copy.sessions.groupBy}</DropdownMenuLabel>
            <DropdownMenuRadioGroup
              value={group}
              onValueChange={(value) => set({ group: value as GroupBy })}
            >
              {GROUPS.map((value) => (
                <DropdownMenuRadioItem key={value} value={value}>
                  {copy.sessions.groups[value]}
                </DropdownMenuRadioItem>
              ))}
            </DropdownMenuRadioGroup>
            <DropdownMenuSeparator />
          </>
        )}
        <DropdownMenuLabel>{copy.sessions.sortBy}</DropdownMenuLabel>
        <DropdownMenuRadioGroup
          value={sort}
          onValueChange={(value) => set({ sort: value as SortBy })}
        >
          {SORTS.map((value) => (
            <DropdownMenuRadioItem key={value} value={value}>
              {copy.sessions.sorts[value]}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
        <DropdownMenuSeparator />
        <DropdownMenuCheckboxItem
          checked={narrowed}
          onCheckedChange={(checked) => setFilter(checked ? "active" : "all")}
        >
          {copy.sessions.onlyActive}
        </DropdownMenuCheckboxItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
