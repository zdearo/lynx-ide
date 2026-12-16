import { useId, type ReactNode } from "react";

import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import {
  ROLE_BODY_LIMIT,
  ROLE_NAME_LIMIT,
  roleBodyTooLong,
} from "@/team/role-draft";
import { copy } from "@/ui-copy";

type Field = { value: string; onChange: (value: string) => void };

export function RoleFields({
  name,
  body,
  between,
  disabled,
}: {
  name?: Field;
  body: Field;
  between?: ReactNode;
  disabled?: boolean;
}) {
  const base = useId();
  const text = copy.team.agentSettings;
  return (
    <>
      {name && (
        <div className="grid gap-1.5">
          <Label
            htmlFor={base + "-name"}
            className="text-nested text-muted-foreground"
          >
            {text.roleName}
          </Label>
          <Input
            id={base + "-name"}
            value={name.value}
            placeholder={text.roleNamePlaceholder}
            maxLength={ROLE_NAME_LIMIT}
            disabled={disabled}
            onChange={(event) => name.onChange(event.target.value)}
          />
        </div>
      )}
      {between}
      <div className="grid min-w-0 gap-1.5">
        <Label
          htmlFor={base + "-body"}
          className="text-nested text-muted-foreground"
        >
          {text.instructions}
        </Label>
        <Textarea
          id={base + "-body"}
          value={body.value}
          maxLength={ROLE_BODY_LIMIT}
          placeholder={text.example}
          disabled={disabled}
          onChange={(event) => body.onChange(event.target.value)}
          className="min-h-32 max-h-[34vh]"
        />
        {roleBodyTooLong(body.value) && (
          <p role="alert" className="text-nested text-destructive">
            {text.tooLong}
          </p>
        )}
      </div>
    </>
  );
}
