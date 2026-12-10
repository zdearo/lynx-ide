import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import type { Host } from "@/remote/remote-contract";
import { SidebarEntityIcon } from "@/sidebar-icons/SidebarEntityIcon";
import { remoteProjectCopy as copy } from "@/ui-copy/remote-project";

export const LOCAL_DESTINATION = "local";

export function RemoteHostPicker({
  id,
  hosts,
  value,
  onChange,
  allowLocal = false,
}: {
  id: string;
  hosts: readonly Host[];
  value: string;
  onChange: (id: string) => void;
  allowLocal?: boolean;
}) {
  return (
    <Select
      value={value}
      onValueChange={onChange}
      disabled={!allowLocal && hosts.length === 0}
    >
      <SelectTrigger id={id} className="w-full">
        <SelectValue placeholder={copy.chooseHost} />
      </SelectTrigger>
      <SelectContent position="popper" align="start">
        {allowLocal && (
          <SelectItem value={LOCAL_DESTINATION}>{copy.local}</SelectItem>
        )}
        {hosts.map((host) => (
          <SelectItem key={host.id} value={host.id}>
            <SidebarEntityIcon kind="host" id={host.id} />
            <span className="truncate">{host.label}</span>
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}
