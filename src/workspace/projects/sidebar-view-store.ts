import { create } from "zustand";

export type GroupBy = "project" | "status" | "none";
export type SortBy = "manual" | "recent";
/** What can be reordered by hand. */
export type Ordered = "sessions" | "projects";

interface SidebarView {
  group: GroupBy;
  sort: SortBy;
  /** Ids in the order the user left them; whatever is missing goes after, as it came. */
  order: Record<Ordered, string[]>;
}

const KEY = "lynx.sidebar.view";
const INITIAL: SidebarView = {
  group: "project",
  sort: "manual",
  order: { sessions: [], projects: [] },
};

function read(): SidebarView {
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? "{}") as Partial<
      Record<keyof SidebarView, unknown>
    >;
    const ids = (value: unknown) =>
      Array.isArray(value) ? value.filter((id) => typeof id === "string") : [];
    const order = (saved.order ?? {}) as Partial<Record<Ordered, unknown>>;
    return {
      group:
        saved.group === "status" || saved.group === "none"
          ? saved.group
          : "project",
      sort: saved.sort === "recent" ? "recent" : "manual",
      order: {
        sessions: ids(order.sessions),
        projects: ids(order.projects),
      },
    };
  } catch {
    return INITIAL;
  }
}

/** `items` in the user's order. */
export function byOrder<T>(
  items: readonly T[],
  order: readonly string[],
  id: (item: T) => string,
): T[] {
  const at = (item: T) => {
    const index = order.indexOf(id(item));
    return index === -1 ? order.length : index;
  };
  return [...items].sort((a, b) => at(a) - at(b));
}

/** `ids` with `moved` taking the place `target` has. */
export function movedTo(
  ids: readonly string[],
  moved: string,
  target: string,
): string[] {
  const to = ids.indexOf(target);
  if (to === -1 || !ids.includes(moved)) return [...ids];
  const next = ids.filter((id) => id !== moved);
  next.splice(to, 0, moved);
  return next;
}

export const useSidebarViewStore = create<
  SidebarView & {
    set: (view: Partial<SidebarView>) => void;
  }
>((set, get) => ({
  ...read(),
  set(view) {
    set(view);
    const { group, sort, order } = get();
    try {
      localStorage.setItem(KEY, JSON.stringify({ group, sort, order }));
    } catch {
      // Not remembering is fine.
    }
  },
}));
