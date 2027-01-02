// The workbench state uses the remote domain, independently of how IPC reports errors.
import type { RemoteHost } from "@/bindings";

export type Host = RemoteHost;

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
  saveHost(
    label: string,
    alias: string,
    directory?: string,
    id?: string,
  ): Promise<Host>;
  removeHost(id: string, stop: boolean, force: boolean): Promise<unknown>;
  probeHost(id: string): Promise<unknown>;
  checkouts(): Promise<Checkout[]>;
  startPreview(hostId: string, port: number): Promise<Preview>;
  previews(): Promise<Preview[]>;
  stopPreview(id: string): Promise<unknown>;
}
