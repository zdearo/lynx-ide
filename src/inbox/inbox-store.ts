import { create } from "zustand";

/** The item open over the workspace; none while the user only looks at the list. */
export const useInboxStore = create<{
  selected: string | null;
  select: (key: string | null) => void;
}>((set) => ({
  selected: null,
  select: (selected) => set({ selected }),
}));
