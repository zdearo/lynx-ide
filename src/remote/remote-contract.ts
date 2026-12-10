// The workbench state uses the remote domain, independently of how IPC reports errors.
export interface Host {
  id: string;
  label: string;
  alias: string;
}

export interface Checkout {
  id: string;
  hostId: string;
  linkedRepoId?: string | null;
  scopeId?: string | null;
  displayName?: string | null;
  checkout: {
    path: string;
    gitCommonDir: string;
    gitIdentity?: string;
    branch: string | null;
    head: string;
  };
}

export interface FileEntry {
  name: string;
  path: string;
  kind: "directory" | "file" | "symlink";
}

export interface FileVersion {
  path: string;
  content: string;
  revision: string;
}

export interface GitFile {
  path: string;
  originalPath: string | null;
  indexStatus: string;
  worktreeStatus: string;
}

export interface Worktree {
  path: string;
  branch: string | null;
  bare: boolean;
  prunable: boolean;
}

export interface Preview {
  id: string;
  hostId: string;
  remotePort: number;
  localPort: number;
  url: string;
  state: "connecting" | "ready" | "disconnected";
  detail: string | null;
}

export interface RemoteApi {
  hosts(): Promise<Host[]>;
  saveHost(label: string, alias: string): Promise<Host>;
  removeHost(id: string): Promise<unknown>;
  probeHost(id: string): Promise<unknown>;
  checkouts(): Promise<Checkout[]>;
  openCheckout(hostId: string, path: string): Promise<Checkout>;
  forgetCheckout(id: string): Promise<unknown>;
  files(id: string, path: string): Promise<FileEntry[]>;
  read(id: string, path: string): Promise<FileVersion>;
  save(
    id: string,
    path: string,
    revision: string,
    text: string,
  ): Promise<FileVersion>;
  git(id: string): Promise<GitFile[]>;
  diff(id: string, path: string | null, staged: boolean): Promise<string>;
  worktrees(id: string): Promise<Worktree[]>;
  createWorktree(id: string, path: string, branch: string): Promise<Checkout>;
  startPreview(hostId: string, port: number): Promise<Preview>;
  previews(): Promise<Preview[]>;
  stopPreview(id: string): Promise<unknown>;
}

export class RemoteFileConflict extends Error {}
