import { Children, useId, type ReactNode } from "react";

/** Dense controls with a common gutter and dividers, keeping the heading outside the card. */
export function SettingsFieldGroup({
  title,
  children,
}: {
  title: string;
  children: ReactNode;
}) {
  const id = useId();
  return (
    <section aria-labelledby={id} className="grid min-w-0 gap-2">
      <h3 id={id} className="text-ui font-semibold">
        {title}
      </h3>
      <div className="divide-y divide-hairline overflow-hidden rounded-lg border border-hairline bg-sidebar">
        {Children.map(children, (child) =>
          child ? <div className="min-w-0 px-3.5 py-3">{child}</div> : null,
        )}
      </div>
    </section>
  );
}
