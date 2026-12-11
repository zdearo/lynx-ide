import { useEffect, useRef, useState } from "react";
import {
  ArrowLeftIcon,
  ArrowClockwiseIcon,
  FileTextIcon,
  NotePencilIcon,
  NotebookIcon,
  PathIcon,
} from "@phosphor-icons/react";

import {
  commands,
  type BotHomeDocument,
  type BotHomeFile,
  type BotHomeIndex,
} from "@/bindings";
import { BotMarkdown } from "@/bots/BotMarkdown";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { copy } from "@/ui-copy";

import { homeFileKey, homeSession, type HomeDraft } from "./bot-home-session";
import { reportSavedEvent } from "./SaveBotReport";

const words = copy.bots.home;
const INSTRUCTIONS = { kind: "instructions" } as const;
const MEMORY = { kind: "memory" } as const;

export function BotHomePanel({ botId }: { botId: string }) {
  return <Files key={botId} botId={botId} />;
}

function Files({ botId }: { botId: string }) {
  const [file, setFile] = useState<BotHomeFile | null>(
    () => homeSession.location(botId) ?? null,
  );
  const [refresh, setRefresh] = useState(0);
  const [index, setIndex] = useState<BotHomeIndex | null>(null);
  const [problem, setProblem] = useState(false);
  const firstRow = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    function reportSaved(event: Event) {
      if (event instanceof CustomEvent && event.detail === botId) {
        setRefresh((value) => value + 1);
      }
    }
    window.addEventListener(reportSavedEvent, reportSaved);
    return () => window.removeEventListener(reportSavedEvent, reportSaved);
  }, [botId]);

  useEffect(() => {
    let current = true;
    commands.botsHomeList(botId).then(
      (result) => {
        if (!current) return;
        if (result.status === "ok") {
          setIndex(result.data);
          setProblem(false);
        } else setProblem(true);
      },
      () => {
        if (current) setProblem(true);
      },
    );
    return () => {
      current = false;
    };
  }, [botId, refresh]);

  function open(next: BotHomeFile | null) {
    homeSession.select(botId, next);
    setFile(next);
    if (next === null) {
      requestAnimationFrame(() => firstRow.current?.focus());
    }
  }

  return (
    <section
      aria-label={words.title}
      className="flex h-full min-h-0 min-w-0 flex-col"
      data-bot-home-files
    >
      {file ? (
        <Document
          key={homeFileKey(file)}
          botId={botId}
          file={file}
          versions={
            file.kind === "report"
              ? index?.reports.find((report) => report.name === file.name)
                  ?.versions
              : undefined
          }
          onBack={() => open(null)}
          onVersion={(version) => {
            if (file.kind === "report") open({ ...file, version });
          }}
        />
      ) : (
        <div className="min-h-0 flex-1 overflow-auto px-3 py-3">
          <div className="mb-4 flex gap-2">
            <div className="min-w-0 flex-1">
              <h3 className="text-ui font-semibold">{words.title}</h3>
              <p className="mt-1 text-meta text-muted-foreground">
                {words.summary}
              </p>
            </div>
            <TooltipIconButton
              label={words.refresh}
              onClick={() => setRefresh((value) => value + 1)}
            >
              <ArrowClockwiseIcon />
            </TooltipIconButton>
          </div>
          <h4 className="mb-1 text-meta font-medium text-muted-foreground">
            {words.profile}
          </h4>
          <ListRow
            buttonRef={firstRow}
            type="instructions"
            title={words.instructions}
            subtitle={words.instructionsPath}
            onClick={() => open(INSTRUCTIONS)}
          />
          <ListRow
            type="memory"
            title={words.memory}
            subtitle={words.memoryPath}
            onClick={() => open(MEMORY)}
          />
          {problem && (
            <p role="alert" className="my-3 text-meta text-destructive">
              {words.loadFailed}
            </p>
          )}
          {!index && !problem && (
            <p role="status" className="my-3 text-meta text-muted-foreground">
              {words.loading}
            </p>
          )}
          {index && (
            <>
              <h4 className="mt-4 mb-1 text-meta font-medium text-muted-foreground">
                {words.topics}
              </h4>
              {index.topics.length === 0 && (
                <p className="px-2 py-1 text-meta text-muted-foreground">
                  {words.noTopics}
                </p>
              )}
              {index.topics.map(({ name, title }) => (
                <ListRow
                  key={name}
                  type="topic"
                  title={title}
                  subtitle={`${name}.md`}
                  name={name}
                  onClick={() => open({ kind: "topic", name })}
                />
              ))}
              <h4 className="mt-4 mb-1 text-meta font-medium text-muted-foreground">
                {words.reports}
              </h4>
              {index.reports.length === 0 && (
                <p className="px-2 py-1 text-meta text-muted-foreground">
                  {words.noReports}
                </p>
              )}
              {index.reports.map(({ name, versions }) => (
                <ListRow
                  key={name}
                  type="report"
                  title={name}
                  subtitle={words.version(versions[0])}
                  name={name}
                  onClick={() =>
                    open({ kind: "report", name, version: versions[0] })
                  }
                />
              ))}
            </>
          )}
        </div>
      )}
    </section>
  );
}

const icons = {
  instructions: NotePencilIcon,
  memory: NotebookIcon,
  topic: PathIcon,
  report: FileTextIcon,
};

function ListRow({
  buttonRef,
  name,
  title,
  subtitle,
  type,
  onClick,
}: {
  buttonRef?: React.Ref<HTMLButtonElement>;
  name?: string;
  title: string;
  subtitle: string;
  type: BotHomeFile["kind"];
  onClick: () => void;
}) {
  const Icon = icons[type];
  return (
    <button
      ref={buttonRef}
      type="button"
      onClick={onClick}
      className="flex w-full items-center gap-2 rounded-md px-2 py-2 text-left hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring"
      data-bot-home-open={name ? `${type}:${name}` : type}
    >
      <Icon aria-hidden="true" className="shrink-0 text-muted-foreground" />
      <span className="min-w-0 flex-1">
        <span className="block truncate text-ui">{title}</span>
        <span className="block truncate text-meta text-muted-foreground">
          {subtitle}
        </span>
      </span>
    </button>
  );
}

function errorLabel(kind: string, file: BotHomeFile) {
  if (kind === "conflict") return words.conflict;
  if (kind === "tooLarge") return words.tooLarge;
  if (kind === "invalidRequest" && file.kind === "instructions")
    return words.invalidInstructions;
  return words.saveFailed;
}

function Document({
  botId,
  file,
  versions,
  onBack,
  onVersion,
}: {
  botId: string;
  file: BotHomeFile;
  versions?: number[];
  onBack: () => void;
  onVersion: (version: number) => void;
}) {
  const [draft, setDraft] = useState<HomeDraft | null>(
    () => homeSession.draft(botId, file) ?? null,
  );
  const [problem, setProblem] = useState<string | null>(null);
  const [latest, setLatest] = useState<BotHomeDocument | null>(null);
  const [loading, setLoading] = useState(() => !homeSession.draft(botId, file));
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const [preview, setPreview] = useState(file.kind === "report");
  const focus = useRef<HTMLHeadingElement>(null);
  const mounted = useRef(false);
  const dirty = draft !== null && draft.text !== draft.base.text;
  const readonly = file.kind === "report";

  useEffect(() => {
    let current = true;
    mounted.current = true;
    focus.current?.focus();
    if (!homeSession.draft(botId, file)) {
      commands.botsHomeRead(botId, file).then(
        (result) => {
          if (!current) return;
          if (result.status === "ok") {
            setDraft({ base: result.data, text: result.data.text });
            setLoading(false);
          } else {
            setProblem(words.readFailed);
            setLoading(false);
          }
        },
        () => {
          if (!current) return;
          setProblem(words.readFailed);
          setLoading(false);
        },
      );
    }
    return () => {
      current = false;
      mounted.current = false;
    };
  }, [botId, file]);

  function change(text: string) {
    if (!draft) return;
    const next = { ...draft, text };
    homeSession.write(botId, file, next);
    setDraft(next);
    setSaved(false);
  }

  async function readLatest() {
    try {
      const result = await commands.botsHomeRead(botId, file);
      if (!mounted.current) return;
      if (result.status === "ok") {
        if (dirty) setLatest(result.data);
        else {
          setDraft({ base: result.data, text: result.data.text });
          setProblem(null);
        }
      } else setProblem(words.readFailed);
    } catch {
      if (mounted.current) setProblem(words.readFailed);
    }
  }

  async function save() {
    if (!draft || !dirty || readonly || saving) return;
    setSaving(true);
    setProblem(null);
    setLatest(null);
    try {
      const result = await commands.botsHomeSave(
        botId,
        file,
        draft.base.revision,
        draft.text,
      );
      if (result.status === "ok") {
        // If this panel closed mid-save, remove only the exact draft sent. A reopened or different
        // layout may already have newer edits for this document.
        const current = homeSession.draft(botId, file);
        if (
          current?.text === draft.text &&
          current.base.revision === draft.base.revision
        ) {
          homeSession.clear(botId, file);
        } else if (current && current.base.revision === draft.base.revision) {
          homeSession.write(botId, file, {
            base: result.data,
            text: current.text,
          });
        }
        if (mounted.current) {
          setDraft({ base: result.data, text: result.data.text });
          setSaved(true);
        }
      } else if (mounted.current)
        setProblem(errorLabel(result.error.kind, file));
    } catch {
      if (mounted.current) setProblem(words.saveFailed);
    } finally {
      if (mounted.current) setSaving(false);
    }
  }

  const title =
    file.kind === "instructions"
      ? words.instructions
      : file.kind === "memory"
        ? words.memory
        : file.name;

  return (
    <>
      <div className="flex min-w-0 shrink-0 items-center gap-2 border-b border-sidebar-border px-2 py-2">
        <TooltipIconButton label={words.back} onClick={onBack}>
          <ArrowLeftIcon />
        </TooltipIconButton>
        <h3
          ref={focus}
          tabIndex={-1}
          className="min-w-0 flex-1 truncate text-ui font-semibold outline-none"
        >
          {title}
        </h3>
        {!readonly && (
          <Button
            size="xs"
            variant="secondary"
            disabled={!draft}
            onClick={() => setPreview(!preview)}
          >
            {preview ? words.edit : words.preview}
          </Button>
        )}
        {file.kind === "report" && versions && versions.length > 1 && (
          <select
            aria-label={words.versions}
            className="max-w-full rounded-md border border-border bg-sidebar p-1 text-meta"
            value={file.version}
            onChange={(event) => onVersion(Number(event.target.value))}
          >
            {versions.map((version) => (
              <option key={version} value={version}>
                {words.version(version)}
              </option>
            ))}
          </select>
        )}
      </div>
      <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-auto px-3 py-3">
        {loading && (
          <p role="status" className="text-meta text-muted-foreground">
            {words.loading}
          </p>
        )}
        {problem && (
          <div className="rounded-md border border-destructive/30 bg-destructive/10 p-2 text-meta">
            <p role="alert">{problem}</p>
            <Button size="xs" variant="ghost" onClick={() => void readLatest()}>
              {dirty ? words.compare : words.reload}
            </Button>
          </div>
        )}
        {latest && (
          <div className="grid gap-1 rounded-md border border-border p-2 text-meta">
            <p className="font-medium">{words.diskCopy}</p>
            <pre className="max-h-32 overflow-auto whitespace-pre-wrap">
              {latest.text}
            </pre>
            <Button
              size="xs"
              variant="outline"
              onClick={() => {
                homeSession.clear(botId, file);
                setDraft({ base: latest, text: latest.text });
                setLatest(null);
                setProblem(null);
              }}
            >
              {words.discard}
            </Button>
          </div>
        )}
        {draft &&
          (preview ? (
            <div
              className="min-w-0 text-ui leading-relaxed break-words"
              data-bot-home-content
            >
              {draft.text ? (
                <BotMarkdown>{draft.text}</BotMarkdown>
              ) : (
                <p className="text-muted-foreground">{words.emptyDocument}</p>
              )}
            </div>
          ) : (
            <Textarea
              className="min-h-40 flex-1 resize-none font-mono text-meta"
              data-bot-home-draft
              aria-label={title}
              disabled={saving}
              value={draft.text}
              onChange={(event) => change(event.target.value)}
              onKeyDown={(event) => {
                if (
                  (event.metaKey || event.ctrlKey) &&
                  event.key.toLowerCase() === "s"
                ) {
                  event.preventDefault();
                  void save();
                }
              }}
            />
          ))}
      </div>
      <div className="flex min-h-11 shrink-0 items-center gap-2 border-t border-sidebar-border px-3 py-2">
        <p
          role="status"
          className="min-w-0 flex-1 text-meta text-muted-foreground"
        >
          {readonly
            ? words.readonly
            : dirty
              ? words.dirty
              : saved
                ? words.saved
                : ""}
        </p>
        {!readonly && (
          <Button
            data-bot-home-save
            size="sm"
            disabled={!dirty || saving}
            onClick={() => void save()}
          >
            {saving ? words.saving : words.save}
          </Button>
        )}
      </div>
    </>
  );
}
