import { invoke } from "@tauri-apps/api/core";

import type { BotMcpServer } from "@/bindings";

export type McpReview = {
  servers: BotMcpServer[];
  replacing: string[];
  digest: string;
};

export type McpProbe =
  | { status: "connected"; tools: string[] }
  | { status: "failed"; message: string };

export type ManagedSkill = {
  name: string;
  description: string;
  enabled: boolean;
};

export type SkillPreview = {
  name: string;
  markdown: string;
  files: string[];
  digest: string;
};

async function request<T>(
  name: string,
  args: Record<string, unknown>,
): Promise<T> {
  try {
    return await invoke<T>(name, args);
  } catch (error) {
    if (
      error &&
      typeof error === "object" &&
      "message" in error &&
      typeof error.message === "string"
    ) {
      throw new Error(error.message, { cause: error });
    }
    throw error;
  }
}

// The responses contain only the selected Markdown, display-safe endpoints and public metadata.
// MCP configuration stays in its input dialog; it is never loaded back into the frontend.
export const botToolsIpc = {
  mcpReview: (id: string, config: string) =>
    request<McpReview>("bots_mcp_review", { id, config }),
  mcpAddReviewed: (id: string, config: string, digest: string) =>
    request<BotMcpServer[]>("bots_mcp_add_reviewed", { id, config, digest }),
  mcpProbe: (id: string, name: string) =>
    request<McpProbe>("bots_mcp_probe", { id, name }),
  skills: (id: string) =>
    request<ManagedSkill[]>("bots_skills_inventory", { id }),
  previewSkill: (id: string, path: string) =>
    request<SkillPreview>("bots_skill_preview", { id, path }),
  inspectSkill: (id: string, name: string) =>
    request<SkillPreview>("bots_skill_inspect", { id, name }),
  installSkill: (id: string, path: string, name: string, digest: string) =>
    request<ManagedSkill[]>("bots_skill_install_reviewed", {
      id,
      path,
      name,
      digest,
    }),
  setSkillEnabled: (id: string, name: string, enabled: boolean) =>
    request<ManagedSkill[]>("bots_skill_set_enabled", { id, name, enabled }),
};
