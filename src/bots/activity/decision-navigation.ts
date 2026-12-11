import { create } from "zustand";

/** A request to reveal its one persisted card, not a second decision surface. */
export const useDecisionNavigation = create<{
  target: { thread: string; message: string } | null;
}>(() => ({ target: null }));
