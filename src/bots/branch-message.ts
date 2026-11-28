import type { Author } from "@/bindings";

/// Why a message cannot start a branch. Mirrors `bot_branch::history_until` and `branch`, which refuse the
/// same cases on the backend; the screen only uses this to hide or explain the action.
export type BranchBlock = "errorMessage" | "confidential";

export function branchBlock(
  message: { author: Author },
  confidential: boolean,
): BranchBlock | null {
  if (message.author === "error") return "errorMessage";
  if (confidential) return "confidential";
  return null;
}

/// A request id for one branch: the same id is sent again on a retry, so the backend makes one thread. It
/// fits the backend's rule: letters, digits and hyphens, up to 64 characters.
export function newBranchRequest(): string {
  return crypto.randomUUID();
}
