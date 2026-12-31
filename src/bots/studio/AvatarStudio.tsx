import {
  CopyIcon,
  PencilSimpleIcon,
  PlusIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import { RadioGroup } from "radix-ui";
import { useEffect, useState, type ReactNode } from "react";

import type { AvatarKind, BotFace } from "@/bindings";
import { useAvatarLibraryStore } from "@/bots/avatar-library-store";
import { BotAvatar } from "@/bots/BotAvatar";
import {
  BASE_MOODS,
  customRef,
  EMPTY_FACE,
  FACE_COLORS,
  FACE_EYES,
  CLASSIC_SHAPES,
  FACE_SHAPES,
  faceLook,
  NEUTRAL_MOOD,
  PRESET_MOODS,
  type AvatarLibrary,
  type BotSituation,
} from "@/bots/bot-face";
import { DraftForm } from "@/bots/studio/DraftForm";
import {
  ColorEditor,
  MoodEditor,
  ShapeControls,
  ShapeCanvas,
  type Editing,
} from "@/bots/studio/editors";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
import { useNavigationStore } from "@/navigation/navigation-store";
import { copy } from "@/ui-copy";

const SITUATIONS: readonly BotSituation[] = [
  "ready",
  "thinking",
  "tool",
  "waiting",
  "needsYou",
  "unseen",
  "failed",
  "asleep",
];
const KINDS: readonly AvatarKind[] = ["shape", "mood", "color"];
const DRAFT = "draft";

interface Entry {
  value: string;
  label: string;
  /** Set for one of the library, which can be edited and deleted. */
  id?: string;
}

function slug(name: string, fallback: string) {
  const id = name
    .normalize("NFKD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .slice(0, 40)
    .replace(/^-+|-+$/g, "");
  return id || fallback;
}

/**
 * A bot's look on a stage that stays in view, with everything that can change it beside it. With
 * `manage`, the custom shapes, moods and colors are also made, edited and deleted here.
 */
export function AvatarStudio({
  name,
  seed,
  color,
  face,
  onChange,
  manage = false,
}: {
  name: string;
  seed: string;
  /** The colour saved with the bot, worn until another is picked. */
  color: string;
  face: BotFace;
  onChange: (face: BotFace) => void;
  manage?: boolean;
}) {
  const text = copy.bots.studio;
  const library = useAvatarLibraryStore((state) => state.library);
  const load = useAvatarLibraryStore((state) => state.load);
  const save = useAvatarLibraryStore((state) => state.save);
  useEffect(() => void load(), [load]);
  const [tab, setTab] = useState<AvatarKind>("shape");
  const [situation, setSituation] = useState<BotSituation>("ready");
  const [editing, setEditing] = useState<Editing | null>(null);
  const [error, setError] = useState<string | null>(null);

  // What is being edited is worn under a made-up id until it is saved.
  const shown: BotFace = editing
    ? { ...face, [editing.kind]: customRef(DRAFT), kept: null }
    : face;
  const drafts: Partial<AvatarLibrary> | undefined = editing
    ? { [`${editing.kind}s`]: { [DRAFT]: { ...editing.draft, id: DRAFT } } }
    : undefined;
  const look = faceLook(seed, color, shown, library);
  const sample = { name, seed, color, face: shown, drafts, situation };

  function open(next: Editing | null) {
    setError(null);
    setEditing(next);
  }

  async function keep() {
    if (!editing) return;
    const label = editing.draft.name.trim();
    const draft = { ...editing.draft, name: label };
    try {
      const id = await save(
        editing.kind,
        editing.replace ? draft : { ...draft, id: slug(label, editing.kind) },
        editing.replace,
      );
      onChange({ ...face, [editing.kind]: customRef(id), kept: null });
      open(null);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  }

  const entries: Record<AvatarKind, Entry[]> = {
    shape: [
      ...FACE_SHAPES.map((shape) => ({
        value: shape.id,
        label:
          copy.bots.face.shapes[
            shape.id as keyof typeof copy.bots.face.shapes
          ] ?? shape.name,
      })),
      ...Object.entries(library.shapes).map(([id, shape]) => ({
        value: customRef(id),
        label: shape!.name,
        id,
      })),
    ],
    mood: [
      ...BASE_MOODS.map((mood) => ({
        value: mood,
        label: copy.bots.face.moods[mood],
      })),
      ...PRESET_MOODS.map((mood) => ({ value: mood.id, label: mood.name })),
      ...Object.entries(library.moods).map(([id, mood]) => ({
        value: customRef(id),
        label: mood!.name,
        id,
      })),
    ],
    color: [
      ...FACE_COLORS.map((option) => ({
        value: option.id,
        label: copy.bots.face.colours[option.id],
      })),
      ...Object.entries(library.colors).map(([id, option]) => ({
        value: customRef(id),
        label: option!.name,
        id,
      })),
    ],
  };
  const picked: Record<AvatarKind, string> = {
    shape: look.shape,
    mood: look.moodId,
    color: look.colorId,
  };
  const selected = entries[tab].find((entry) => entry.value === picked[tab]);

  /** A copy of what is picked, or the entry itself to change it. */
  function editSelected(replace: boolean) {
    if (!selected) return;
    const label = replace ? selected.label : text.copyOf(selected.label);
    const id = replace ? selected.id! : DRAFT;
    const head = { version: 1 as const, id, name: label };
    if (tab === "shape") {
      open({ kind: tab, replace, draft: { ...look.definition, ...head } });
    } else if (tab === "mood") {
      const spec =
        look.spec ?? (look.mood === "happy" ? { arc: 1 } : undefined);
      open({
        kind: tab,
        replace,
        draft: { ...NEUTRAL_MOOD, ...spec, ...head },
      });
    } else {
      open({ kind: tab, replace, draft: { ...head, hex: look.color } });
    }
  }

  return (
    <div className="@container">
      <div className="grid items-start gap-4 @[33rem]:grid-cols-[14rem_minmax(0,1fr)]">
        <section
          aria-label={text.preview}
          className="grid min-w-0 gap-3 @[33rem]:sticky @[33rem]:top-0"
        >
          <div className="grid min-h-48 place-items-center rounded-lg bg-muted/40 p-4">
            {editing?.kind === "shape" ? (
              <ShapeCanvas
                draft={editing.draft}
                hex={look.color}
                eyeHex={look.eyes}
                onChange={(draft) => setEditing({ ...editing, draft })}
              />
            ) : (
              <BotAvatar {...sample} size="stage" follow />
            )}
          </div>
          <RadioGroup.Root
            aria-label={text.state}
            value={situation}
            onValueChange={(next) => setSituation(next as BotSituation)}
            className="flex flex-wrap gap-1 @[33rem]:grid @[33rem]:grid-cols-3"
          >
            {SITUATIONS.map((value) => (
              <RadioGroup.Item
                key={value}
                value={value}
                className="h-7 rounded-md px-1.5 text-meta text-muted-foreground outline-none transition-colors hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring data-[state=checked]:bg-muted data-[state=checked]:text-foreground motion-reduce:transition-none"
              >
                {text.states[value]}
              </RadioGroup.Item>
            ))}
          </RadioGroup.Root>
          <div className="grid grid-cols-[minmax(0,1fr)_auto] gap-2">
            <figure
              aria-label={text.inList}
              className="flex min-w-0 items-center gap-2 rounded-lg bg-sidebar px-2.5 py-2"
            >
              <BotAvatar {...sample} size="sm" />
              <span className="min-w-0">
                <span className="block truncate text-ui">{name}</span>
                <span className="block truncate text-meta text-muted-foreground">
                  {text.states[situation]}
                </span>
              </span>
            </figure>
            <figure
              aria-label={text.pinned}
              className="grid w-16 justify-items-center gap-1 rounded-lg bg-sidebar px-1 py-2"
            >
              <BotAvatar {...sample} size="md" />
              <span className="max-w-full truncate text-meta">{name}</span>
            </figure>
          </div>
        </section>

        <Tabs
          value={tab}
          onValueChange={(next) => {
            setTab(next as AvatarKind);
            open(null);
          }}
          className="min-w-0 gap-3"
        >
          <TabsList>
            {KINDS.map((kind) => (
              <TabsTrigger key={kind} value={kind}>
                {text.tabs[kind]}
              </TabsTrigger>
            ))}
          </TabsList>
          <TabsContent value={tab} className="grid min-w-0 gap-3">
            {manage && tab !== "color" && (
              <DraftForm key={tab} kind={tab} onDrawn={(next) => open(next)} />
            )}
            {editing ? (
              <form
                className="grid gap-3"
                onSubmit={(event) => {
                  event.preventDefault();
                  if (editing.draft.name.trim()) void keep();
                }}
              >
                <label className="grid gap-1.5 text-meta text-muted-foreground">
                  {text.name}
                  <Input
                    autoFocus
                    value={editing.draft.name}
                    maxLength={40}
                    onChange={(event) =>
                      setEditing({
                        ...editing,
                        draft: { ...editing.draft, name: event.target.value },
                      } as Editing)
                    }
                  />
                </label>
                {editing.kind === "shape" && (
                  <ShapeControls
                    draft={editing.draft}
                    onChange={(draft) => setEditing({ ...editing, draft })}
                  />
                )}
                {editing.kind === "mood" && (
                  <MoodEditor
                    draft={editing.draft}
                    onChange={(draft) => setEditing({ ...editing, draft })}
                  />
                )}
                {editing.kind === "color" && (
                  <ColorEditor
                    draft={editing.draft}
                    onChange={(draft) => setEditing({ ...editing, draft })}
                  />
                )}
                {error && (
                  <p role="alert" className="text-meta text-destructive">
                    {error}
                  </p>
                )}
                <div className="sticky bottom-0 flex justify-end gap-2 bg-background py-1">
                  <Button
                    type="button"
                    variant="ghost"
                    onClick={() => open(null)}
                  >
                    {text.discard}
                  </Button>
                  <Button type="submit" disabled={!editing.draft.name.trim()}>
                    {text.save}
                  </Button>
                </div>
              </form>
            ) : (
              <>
                {shapeGroups(tab, entries[tab]).map(([heading, group]) => (
                  <section key={heading ?? tab} className="grid gap-2">
                    {heading && (
                      <h4 className="text-meta text-muted-foreground">
                        {heading}
                      </h4>
                    )}
                    <Grid
                      label={heading ?? text.tabs[tab]}
                      entries={group}
                      value={picked[tab]}
                      onPick={(value) =>
                        onChange({ ...face, [tab]: value, kept: null })
                      }
                      render={(entry) =>
                        tab === "color" ? (
                          <span
                            className="size-9 rounded-full shadow-sm"
                            style={{
                              backgroundColor: faceLook(
                                seed,
                                color,
                                { ...EMPTY_FACE, color: entry.value },
                                library,
                              ).color,
                            }}
                          />
                        ) : (
                          <BotAvatar
                            name={entry.label}
                            seed={seed}
                            color={color}
                            face={{ ...face, [tab]: entry.value, kept: null }}
                            size="xl"
                            tile
                          />
                        )
                      }
                    />
                  </section>
                ))}
                {tab === "color" && (
                  <div className="flex items-center gap-2">
                    <span className="text-meta text-muted-foreground">
                      {text.eyes}
                    </span>
                    <RadioGroup.Root
                      aria-label={text.eyes}
                      value={look.eyesId}
                      onValueChange={(eyes) => onChange({ ...face, eyes })}
                      className="flex gap-1"
                    >
                      {FACE_EYES.map((eyes) => (
                        <RadioGroup.Item
                          key={eyes.id}
                          value={eyes.id}
                          className="h-7 rounded-md px-2 text-ui text-muted-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring data-[state=checked]:bg-muted data-[state=checked]:text-foreground"
                        >
                          {copy.bots.face.eyeColours[eyes.id]}
                        </RadioGroup.Item>
                      ))}
                    </RadioGroup.Root>
                  </div>
                )}
                {manage ? (
                  <Actions
                    key={`${tab}:${selected?.value}`}
                    kind={tab}
                    selected={selected}
                    onCreate={() =>
                      open(
                        tab === "mood"
                          ? {
                              kind: tab,
                              replace: false,
                              draft: {
                                ...NEUTRAL_MOOD,
                                name: text.create.mood,
                              },
                            }
                          : {
                              kind: "color",
                              replace: false,
                              draft: {
                                version: 1,
                                id: DRAFT,
                                name: text.create.color,
                                hex: look.color,
                              },
                            },
                      )
                    }
                    onEdit={editSelected}
                  />
                ) : (
                  <Button
                    type="button"
                    variant="link"
                    className="justify-self-start px-0"
                    onClick={() =>
                      useNavigationStore.getState().openSettings("shapes")
                    }
                  >
                    <PlusIcon aria-hidden />
                    {copy.bots.face.createShape}
                  </Button>
                )}
              </>
            )}
          </TabsContent>
        </Tabs>
      </div>
    </div>
  );
}

/** The shapes come in groups: the classic ones, Lynx's and the person's. */
function shapeGroups(
  tab: AvatarKind,
  entries: Entry[],
): [string | null, Entry[]][] {
  if (tab !== "shape") return [[null, entries]];
  const { groups } = copy.bots.face;
  const all: [string, Entry[]][] = [
    [groups.classic, entries.slice(0, CLASSIC_SHAPES)],
    [groups.lynx, entries.slice(CLASSIC_SHAPES, FACE_SHAPES.length)],
    [groups.own, entries.slice(FACE_SHAPES.length)],
  ];
  return all.filter(([, group]) => group.length > 0);
}

function Grid({
  label,
  entries,
  value,
  onPick,
  render,
}: {
  label: string;
  entries: readonly Entry[];
  value: string;
  onPick: (value: string) => void;
  render: (entry: Entry) => ReactNode;
}) {
  return (
    <RadioGroup.Root
      aria-label={label}
      value={value}
      onValueChange={onPick}
      className="grid grid-cols-[repeat(auto-fill,minmax(5.25rem,1fr))] gap-1"
    >
      {entries.map((entry) => (
        <RadioGroup.Item
          key={entry.value}
          value={entry.value}
          title={entry.label}
          className={cn(
            "grid min-w-0 justify-items-center gap-1 rounded-lg px-1 pt-2.5 pb-1.5 outline-none transition-colors hover:bg-muted/50 focus-visible:ring-2 focus-visible:ring-ring motion-reduce:transition-none",
            "data-[state=checked]:bg-muted",
          )}
        >
          <span className="grid size-12 place-items-center">
            {render(entry)}
          </span>
          <span className="max-w-full truncate text-meta text-muted-foreground">
            {entry.label}
          </span>
        </RadioGroup.Item>
      ))}
    </RadioGroup.Root>
  );
}

function Actions({
  kind,
  selected,
  onCreate,
  onEdit,
}: {
  kind: AvatarKind;
  selected: Entry | undefined;
  onCreate: () => void;
  onEdit: (replace: boolean) => void;
}) {
  const text = copy.bots.studio;
  const remove = useAvatarLibraryStore((state) => state.remove);
  const [deleting, setDeleting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  return (
    <div className="sticky bottom-0 flex flex-wrap items-center gap-2 bg-background py-1">
      {kind !== "shape" && (
        <Button type="button" variant="outline" onClick={onCreate}>
          <PlusIcon aria-hidden />
          {text.create[kind]}
        </Button>
      )}
      <Button
        type="button"
        variant="outline"
        disabled={!selected}
        onClick={() => onEdit(false)}
      >
        <CopyIcon aria-hidden />
        {text.duplicate}
      </Button>
      {selected?.id && (
        <>
          <Button type="button" variant="ghost" onClick={() => onEdit(true)}>
            <PencilSimpleIcon aria-hidden />
            {text.edit}
          </Button>
          <Button
            type="button"
            variant={deleting ? "destructive" : "ghost"}
            onBlur={() => setDeleting(false)}
            onClick={() => {
              if (!deleting) return setDeleting(true);
              void remove(kind, selected.id!).catch((failure: unknown) =>
                setError(errorMessage(failure)),
              );
            }}
          >
            <TrashIcon aria-hidden />
            {deleting ? text.confirmDelete : text.delete}
          </Button>
        </>
      )}
      {error && (
        <p role="alert" className="text-meta text-destructive">
          {error}
        </p>
      )}
    </div>
  );
}
