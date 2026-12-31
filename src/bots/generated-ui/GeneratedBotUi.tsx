import {
  createContext,
  useCallback,
  useContext,
  useId,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { JSONUIProvider, Renderer, defineRegistry } from "@json-render/react";
import { Separator } from "@ui-sdk/react/separator";
import { Input } from "@ui-sdk/react/input";
import { Textarea } from "@ui-sdk/react/textarea";

import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import { catalog, type PropsOf } from "@/bots/generated-ui/catalog";
import {
  Badge,
  BlockIcon,
  Progress,
  Stat,
  Timeline,
} from "@/bots/generated-ui/DisplayBlocks";
import { TONE_COLOR } from "@/bots/generated-ui/tone-colors";
import { LinkCards } from "@/bots/generated-ui/LinkCards";
import { GeneratedPlot, PlotMark } from "@/bots/generated-ui/GeneratedPlot";
import {
  LocalCheckbox,
  LocalCopy,
  LocalDisclosure,
  LocalInput,
  LocalNumber,
  LocalSelect,
  LocalSlider,
  LocalSwitch,
  LocalValue,
} from "@/bots/generated-ui/LocalControls";
import { Scalar, type LocalState } from "@/bots/generated-ui/local-state";
import { LocalUiContext } from "@/bots/generated-ui/local-context";
import {
  formResponseText,
  runExclusive,
  type FormAnswer,
} from "@/bots/generated-ui/form-response";
import {
  checkGeneratedUiSpec,
  withNodeIds,
  type GeneratedUiSpec,
} from "@/bots/generated-ui/spec";
import { copy } from "@/ui-copy";
import { cn } from "@/lib/utils";

/** Props the renderer adds after validation: the element's key, for the parts that need an identity. */
type Identified<K extends "Form" | "ChoiceField" | "TextField"> = PropsOf<K> & {
  nodeId: string;
};

const GAP: Record<PropsOf<"Stack">["gap"], string> = {
  sm: "gap-1",
  md: "gap-2.5",
  lg: "gap-4",
};

/** The checked spec and the send callback, handed to every renderer through context. */
interface GeneratedUiValue {
  spec: GeneratedUiSpec;
  onRespond?: (response: string) => Promise<void>;
}

const GeneratedUiContext = createContext<GeneratedUiValue | null>(null);

function useGeneratedUi(): GeneratedUiValue | null {
  return useContext(GeneratedUiContext);
}

/** The values the person has chosen in a Form, by field key, and the setter the fields use. */
interface FormContextValue {
  values: Record<string, string[]>;
  setValue: (key: string, value: string[]) => void;
}

const FormContext = createContext<FormContextValue | null>(null);

/** Every field below a Form, in document order, so the reply can name them. */
function fieldsOf(
  spec: GeneratedUiSpec,
  key: string,
): { key: string; label: string; bind?: string }[] {
  const found: { key: string; label: string; bind?: string }[] = [];
  const visit = (id: string) => {
    const element = spec.elements[id];
    if (!element) return;
    const { label, bind } = element.props;
    if (typeof label === "string") {
      if (typeof bind === "string") found.push({ key: id, label, bind });
      else if (element.type === "ChoiceField" || element.type === "TextField") {
        found.push({ key: id, label });
      }
    }
    element.children.forEach(visit);
  };
  visit(key);
  return found;
}

type FormStatus = "idle" | "sending" | "sent" | "failed";

/**
 * Collects the fields' values and sends them as one text. Sending is one at a time, and a failure keeps
 * every value so the person can try again.
 */
function FormView({
  props,
  children,
}: {
  props: Identified<"Form">;
  children: ReactNode;
}) {
  const generated = useGeneratedUi();
  const local = useContext(LocalUiContext);
  const [values, setValues] = useState<Record<string, string[]>>({});
  const [status, setStatus] = useState<FormStatus>("idle");
  // A ref, not state: a second click before the next render must not start a second send.
  const busy = useRef(false);
  const onRespond = generated?.onRespond;
  const locked = status === "sending" || status === "sent" || !onRespond;

  const setValue = useCallback((key: string, value: string[]) => {
    setValues((current) => ({ ...current, [key]: value }));
  }, []);

  async function submit(event: { preventDefault(): void }) {
    event.preventDefault();
    if (locked || !onRespond || !generated) return;
    const answers: FormAnswer[] = fieldsOf(generated.spec, props.nodeId).map(
      (field) => ({
        label: field.label,
        values: field.bind
          ? [String(local.state[field.bind.slice(1)])]
          : (values[field.key] ?? []),
      }),
    );
    const text = formResponseText(props.title, answers);
    setStatus("sending");
    const outcome = await runExclusive(busy, () =>
      onRespond(text).then(
        () => "sent" as const,
        () => "failed" as const,
      ),
    );
    if (outcome === "busy") return;
    setStatus(outcome);
  }

  return (
    <FormContext.Provider value={{ values, setValue }}>
      <form onSubmit={submit} className="flex flex-col gap-2.5">
        {props.title && <p className="text-ui font-medium">{props.title}</p>}
        <fieldset
          disabled={locked}
          className="flex flex-col gap-2.5 disabled:opacity-60"
        >
          <LocalUiContext.Provider
            value={{ ...local, interactive: local.interactive && !locked }}
          >
            {children}
          </LocalUiContext.Provider>
        </fieldset>
        <div className="flex items-center gap-2.5">
          <Button type="submit" size="sm" disabled={locked}>
            {props.submitLabel}
          </Button>
          {status === "sending" && (
            <p className="text-meta text-muted-foreground">
              {copy.bots.generatedUi.sending}
            </p>
          )}
          {status === "sent" && (
            <p className="text-meta text-muted-foreground" aria-live="polite">
              {copy.bots.generatedUi.sent}
            </p>
          )}
          {status === "failed" && (
            <p role="alert" className="text-meta text-destructive">
              {copy.bots.generatedUi.failed}
            </p>
          )}
        </div>
      </form>
    </FormContext.Provider>
  );
}

function ChoiceFieldView({ props }: { props: Identified<"ChoiceField"> }) {
  const form = useContext(FormContext);
  if (!form) return null;
  const { nodeId, label, options, multiple } = props;
  const selected = form.values[nodeId] ?? [];

  // An arrow, not a declaration: the narrowing from the guard above only reaches a const closure.
  const toggle = (option: string) => {
    if (!multiple) return form.setValue(nodeId, [option]);
    form.setValue(
      nodeId,
      selected.includes(option)
        ? selected.filter((item) => item !== option)
        : [...selected, option],
    );
  };

  return (
    <fieldset className="flex flex-col gap-1.5">
      <legend className="mb-1 text-meta text-muted-foreground">{label}</legend>
      <div className="flex flex-wrap gap-1.5">
        {options.map((option) => {
          const on = selected.includes(option);
          return (
            <Button
              key={option}
              type="button"
              size="sm"
              variant={on ? "secondary" : "outline"}
              aria-pressed={on}
              onClick={() => toggle(option)}
            >
              {option}
            </Button>
          );
        })}
      </div>
    </fieldset>
  );
}

function TextFieldView({ props }: { props: Identified<"TextField"> }) {
  const form = useContext(FormContext);
  const inputId = useId();
  if (!form) return null;
  const { nodeId, label, placeholder, multiline } = props;
  const value = form.values[nodeId]?.[0] ?? "";
  const change = (text: string) =>
    form.setValue(nodeId, text === "" ? [] : [text]);
  const common = {
    id: inputId,
    value,
    placeholder,
    onValueChange: change,
    maxLength: 4000,
    className:
      "block w-full rounded-md bg-muted px-2 py-1.5 outline-none focus-visible:ring-2 focus-visible:ring-ring",
  };

  return (
    <div className="flex flex-col gap-1.5">
      <Label htmlFor={inputId} className="text-meta text-muted-foreground">
        {label}
      </Label>
      {multiline ? <Textarea {...common} rows={3} /> : <Input {...common} />}
    </div>
  );
}

/**
 * The catalog's renderers: one per component type, all placed in the registry the Renderer reads. Each
 * one draws its props as plain data; none reaches the network, the state of the app, or any command.
 */
const { registry } = defineRegistry(catalog, {
  components: {
    Grid: ({ props, children }) => (
      <div
        className={cn("grid", GAP[props.gap])}
        style={{
          gridTemplateColumns: `repeat(${props.columns}, minmax(0, 1fr))`,
        }}
      >
        {children}
      </div>
    ),
    Icon: ({ props }) => <BlockIcon {...props} />,
    Stat: ({ props }) => <Stat {...props} />,
    Badge: ({ props }) => <Badge {...props} />,
    Progress: ({ props }) => <Progress {...props} />,
    LinkCards: ({ props }) => <LinkCards {...props} />,
    Timeline: ({ props }) => <Timeline {...props} />,
    Stack: ({ props, children }) => (
      <div className={cn("flex flex-col", GAP[props.gap])}>{children}</div>
    ),
    Row: ({ props, children }) => (
      <div
        className={cn(
          "flex items-center",
          GAP[props.gap],
          props.wrap && "flex-wrap",
        )}
      >
        {children}
      </div>
    ),
    Card: ({ props, children }) => (
      <section
        aria-label={props.title}
        className="flex flex-col gap-2.5 rounded-lg bg-card p-3 text-card-foreground"
      >
        {props.title && <p className="text-ui font-medium">{props.title}</p>}
        {children}
      </section>
    ),
    Heading: ({ props }) =>
      props.level === 3 ? (
        <h4 className="text-ui font-medium text-muted-foreground">
          {props.text}
        </h4>
      ) : (
        <h3 className="text-ui font-semibold">{props.text}</h3>
      ),
    Text: ({ props }) => (
      <p
        className={cn(
          "whitespace-pre-wrap",
          props.tone === "muted" && "text-muted-foreground",
        )}
      >
        {props.text}
      </p>
    ),
    Table: ({ props, children }) => (
      <div className="overflow-x-auto">
        <table className="w-full border-collapse text-meta">
          {props.headers.length > 0 && (
            <thead>
              <tr>
                {props.headers.map((header, index) => (
                  <th
                    key={index}
                    className="border-b border-border px-2 py-1 text-left font-medium"
                  >
                    {header}
                  </th>
                ))}
              </tr>
            </thead>
          )}
          <tbody>
            {children}
            {props.rows.map((row, rowIndex) => (
              <tr key={rowIndex}>
                {row.map((cell, cellIndex) => (
                  <td
                    key={cellIndex}
                    className="border-b border-border px-2 py-1"
                  >
                    {cell}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    ),
    TableRow: ({ children }) => <tr>{children}</tr>,
    TableCell: ({ props, children }) => {
      const Cell = props.heading ? "th" : "td";
      return (
        <Cell
          scope={props.heading ? "row" : undefined}
          className={cn(
            "border-b border-border px-2 py-1 align-middle",
            props.align === "right" ? "text-right" : "text-left",
          )}
        >
          {children}
        </Cell>
      );
    },
    Checkbox: ({ props }) => <LocalCheckbox {...props} />,
    Switch: ({ props }) => <LocalSwitch {...props} />,
    Input: ({ props }) => <LocalInput {...props} />,
    Select: ({ props }) => <LocalSelect {...props} />,
    Collapsible: ({ props, children }) => (
      <LocalDisclosure {...props}>{children}</LocalDisclosure>
    ),
    NumberInput: ({ props }) => <LocalNumber {...props} />,
    Slider: ({ props }) => <LocalSlider {...props} />,
    Value: ({ props }) => <LocalValue {...props} />,
    Copy: ({ props }) => <LocalCopy {...props} />,
    Divider: () => <Separator className="my-1 border-t border-border" />,
    Form: ({ props, children }) => (
      <FormView props={props as Identified<"Form">}>{children}</FormView>
    ),
    ChoiceField: ({ props }) => (
      <ChoiceFieldView props={props as Identified<"ChoiceField">} />
    ),
    TextField: ({ props }) => (
      <TextFieldView props={props as Identified<"TextField">} />
    ),
    Svg: ({ props, children }) => (
      <GeneratedPlot {...props}>{children}</GeneratedPlot>
    ),
    Line: ({ props }) => (
      <line
        x1={props.x1}
        y1={props.y1}
        x2={props.x2}
        y2={props.y2}
        strokeWidth={props.width}
        strokeLinecap="round"
        style={{ stroke: TONE_COLOR[props.tone] }}
      />
    ),
    Rect: ({ props }) => (
      <PlotMark detail={props.detail}>
        <rect
          x={props.x}
          y={props.y}
          width={props.width}
          height={props.height}
          rx={Math.min(3, props.width / 2, props.height / 2)}
          style={{ fill: TONE_COLOR[props.tone] }}
        />
      </PlotMark>
    ),
    Circle: ({ props }) => (
      <PlotMark detail={props.detail}>
        <circle
          cx={props.cx}
          cy={props.cy}
          r={props.r}
          style={{ fill: TONE_COLOR[props.tone] }}
        />
      </PlotMark>
    ),
    Label: ({ props }) => (
      <text
        x={props.x}
        y={props.y}
        className="pointer-events-none select-none font-sans tabular-nums"
        fontSize={12}
        style={{ fill: TONE_COLOR[props.tone] }}
      >
        {props.text}
      </text>
    ),
  },
});

/**
 * Draws a spec the bot wrote. It renders only after the same checks as parsing, and a form sends only
 * its own values, as text, through `onRespond`.
 */
export function GeneratedBotUi({
  spec,
  onRespond,
  interactive = true,
}: {
  spec: GeneratedUiSpec;
  onRespond?: (response: string) => Promise<void>;
  interactive?: boolean;
}) {
  const [edits, setEdits] = useState<LocalState>({});
  const state = useMemo(
    () => ({ ...spec.state, ...edits }),
    [spec.state, edits],
  );
  const checked = useMemo(
    () => checkGeneratedUiSpec(spec.state ? { ...spec, state } : spec),
    [spec, state],
  );
  const runtime = useMemo(
    () => (checked.ok ? withNodeIds(checked.spec) : null),
    [checked],
  );
  const set = useCallback(
    (path: string, value: Scalar) => {
      const key = path.slice(1);
      if (
        !interactive ||
        !spec.state ||
        !Object.hasOwn(spec.state, key) ||
        !Scalar.safeParse(value).success
      )
        return;
      setEdits((current) => {
        const next = { ...current, [key]: value };
        const valid = checkGeneratedUiSpec({
          ...spec,
          state: { ...spec.state, ...next },
        });
        return valid.ok ? next : current;
      });
    },
    [interactive, spec],
  );

  if (!runtime) return null;
  const rootType = runtime.elements[runtime.root].type;
  const hasSurface = rootType === "Card" || rootType === "Svg";
  return (
    <GeneratedUiContext.Provider value={{ spec: runtime, onRespond }}>
      <LocalUiContext.Provider value={{ state, set, interactive }}>
        <JSONUIProvider registry={registry}>
          <div
            data-slot={hasSurface ? undefined : "bot-generated-card"}
            className={cn(
              "my-2.5 w-full min-w-0 max-w-3xl",
              !hasSurface &&
                "rounded-lg bg-card p-3 text-card-foreground sm:p-4",
            )}
          >
            <Renderer spec={runtime} registry={registry} />
          </div>
        </JSONUIProvider>
      </LocalUiContext.Provider>
    </GeneratedUiContext.Provider>
  );
}
