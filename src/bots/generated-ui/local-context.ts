import { createContext } from "react";

import type { LocalState, Scalar } from "@/bots/generated-ui/local-state";

export const LocalUiContext = createContext<{
  state: LocalState;
  set: (path: string, value: Scalar) => void;
  interactive: boolean;
}>({ state: {}, set: () => undefined, interactive: false });
