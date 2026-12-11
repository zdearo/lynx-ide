import { useEffect, useRef, useState } from "react";
import {
  ArrowLeftIcon,
  ArrowClockwiseIcon,
  CaretRightIcon,
  EyeIcon,
  FloppyDiskIcon,
  FolderSimpleIcon,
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
import { BotAvatar } from "@/bots/BotAvatar";
import { useBotsStore } from "@/bots/bots-store";
import { BotMarkdown } from "@/bots/BotMarkdown";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { cn } from "@/lib/utils";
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
  const bot = useBotsStore((state) =>
    state.bots?.find((item) => item.id === botId),
  );
  const rows = useRef(new Map<string, HTMLButtonElement>());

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
    if (next === null && file) {
      const key = rowKey(file);
      requestAnimationFrame(() =>
        (rows.current.get(key) ?? rows.current.get("instructions"))?.focus(),
      );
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
          topicTitle={
            file.kind === "topic"
              ? index?.topics.find((topic) => topic.name === file.name)?.title
              : undefined
          }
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
        <div className="min-h-0 min-w-0 flex-1 space-y-5 overflow-auto p-3">
          <div className="flex min-w-0 items-center gap-2.5 rounded-lg border border-sidebar-border bg-card/60 p-3">
            {bot ? (
              <BotAvatar
                size="md"
                name={bot.name}
                seed={bot.id}
                color={bot.color}
              />
            ) : (
              <FolderSimpleIcon
                aria-hidden="true"
                className="shrink-0 text-muted-foreground"
              />
            )}
            <div className="min-w-0 flex-1">
              <h3 className="truncate text-ui font-semibold">
                {bot?.name ?? words.title}
              </h3>
              {bot && (
                <p className="text-meta text-muted-foreground">
                  {words.workspace}
                </p>
              )}
            </div>
            <TooltipIconButton
              label={words.refresh}
              onClick={() => setRefresh((value) => value + 1)}
            >
              <ArrowClockwiseIcon />
            </TooltipIconButton>
          </div>
          <FileGroup title={words.profile}>
            <ul className="grid min-w-0 grid-cols-2 gap-1.5">
              <ListRow
                rows={rows}
                file={INSTRUCTIONS}
                title={words.instructions}
                subtitle={words.instructionsHint}
                onClick={() => open(INSTRUCTIONS)}
                featured
              />
              <ListRow
                rows={rows}
                file={MEMORY}
                title={words.memory}
                subtitle={words.memoryHint}
                onClick={() => open(MEMORY)}
                featured
              />
            </ul>
          </FileGroup>
          {problem && (
            <p role="alert" className="text-meta text-destructive">
              {words.loadFailed}
            </p>
          )}
          {!index && !problem && (
            <p role="status" className="text-meta text-muted-foreground">
              {words.loading}
            </p>
          )}
          {index && (
            <>
              <FileGroup title={words.topics} count={index.topics.length}>
                {index.topics.length === 0 ? (
                  <p className="px-1 text-meta text-muted-foreground">
                    {words.noTopics}
                  </p>
                ) : (
                  <ul className="grid min-w-0">
                    {index.topics.map(({ name, title }) => {
                      const topic = { kind: "topic", name } as const;
                      return (
                        <ListRow
                          key={name}
                          rows={rows}
                          file={topic}
                          title={title}
                          onClick={() => open(topic)}
                        />
                      );
                    })}
                  </ul>
                )}
              </FileGroup>
              <FileGroup title={words.reports} count={index.reports.length}>
                {index.reports.length === 0 ? (
                  <p className="px-1 text-meta text-muted-foreground">
                    {words.noReports}
                  </p>
                ) : (
                  <ul className="grid min-w-0">
                    {index.reports.map(({ name, versions }) => {
                      const report = {
                        kind: "report",
                        name,
                        version: versions[0],
                      } as const;
                      return (
                        <ListRow
                          key={name}
                          rows={rows}
                          file={report}
                          title={titleFromSlug(name)}
                          subtitle={words.version(versions[0])}
                          onClick={() => open(report)}
                        />
                      );
                    })}
                  </ul>
                )}
              </FileGroup>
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

function titleFromSlug(name: string) {
  const title = name.replace(/-/g, " ");
  return title.charAt(0).toUpperCase() + title.slice(1);
}

function rowKey(file: BotHomeFile) {
  return "name" in file ? `${file.kind}:${file.name}` : file.kind;
}

function FileGroup({
  title,
  count,
  children,
}: {
  title: string;
  count?: number;
  children: React.ReactNode;
}) {
  return (
    <section aria-label={title} className="min-w-0">
      <h4 className="mb-1.5 flex items-center gap-1.5 px-1 text-meta font-medium text-muted-foreground">
        {title}
        {!!count && <span className="tabular-nums">{count}</span>}
      </h4>
      {children}
    </section>
  );
}

function ListRow({
  rows,
  file,
  title,
  subtitle,
  featured,
  onClick,
}: {
  rows: React.RefObject<Map<string, HTMLButtonElement>>;
  file: BotHomeFile;
  title: string;
  subtitle?: string;
  featured?: boolean;
  onClick: () => void;
}) {
  const Icon = icons[file.kind];
  const key = rowKey(file);
  return (
    <li className="min-w-0">
      <button
        ref={(element) => {
          if (element) rows.current.set(key, element);
          else rows.current.delete(key);
        }}
        type="button"
        onClick={onClick}
        className={cn(
          "flex size-full min-w-0 rounded-md text-left transition-colors hover:bg-sidebar-accent focus-visible:outline-2 focus-visible:outline-ring",
          featured
            ? "flex-col items-start gap-2 border border-sidebar-border bg-card/50 p-2.5"
            : "items-center gap-2 px-1.5 py-2",
        )}
        data-bot-home-open={key}
      >
        <Icon
          aria-hidden="true"
          className={cn(
            "size-4 shrink-0",
            featured ? "text-foreground" : "text-muted-foreground",
          )}
        />
        <span className="w-full min-w-0 flex-1">
          <span
            className="block truncate text-nested font-medium"
            title={title}
          >
            {title}
          </span>
          {subtitle && (
            <span className="mt-0.5 block text-meta leading-snug text-muted-foreground">
              {subtitle}
            </span>
          )}
        </span>
        {!featured && (
          <CaretRightIcon
            aria-hidden="true"
            className="size-3 shrink-0 text-muted-foreground"
          />
        )}
      </button>
    </li>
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
  topicTitle,
  versions,
  onBack,
  onVersion,
}: {
  botId: string;
  file: BotHomeFile;
  topicTitle?: string;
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
        : file.kind === "report"
          ? titleFromSlug(file.name)
          : (topicTitle ?? titleFromSlug(file.name));
  const filename =
    file.kind === "instructions"
      ? words.instructionsPath
      : file.kind === "memory"
        ? words.memoryPath
        : file.kind === "topic"
          ? `${file.name}.md`
          : words.readonly;
  const Icon = icons[file.kind];

  return (
    <>
      <div className="flex min-w-0 shrink-0 items-center gap-2 border-b border-sidebar-border p-2.5">
        <TooltipIconButton label={words.back} onClick={onBack}>
          <ArrowLeftIcon />
        </TooltipIconButton>
        <Icon
          aria-hidden="true"
          className="size-4 shrink-0 text-muted-foreground"
        />
        <div className="min-w-0 flex-1">
          <h3
            ref={focus}
            tabIndex={-1}
            className="truncate text-ui font-semibold outline-none"
          >
            {title}
          </h3>
          <p className="truncate text-meta text-muted-foreground">{filename}</p>
        </div>
        {!readonly && (
          <>
            <TooltipIconButton
              label={preview ? words.edit : words.preview}
              disabled={!draft || saving}
              onClick={() => setPreview(!preview)}
            >
              {preview ? <NotePencilIcon /> : <EyeIcon />}
            </TooltipIconButton>
            <TooltipIconButton
              label={words.save}
              data-bot-home-save
              disabled={!dirty || saving}
              variant={dirty ? "secondary" : "ghost"}
              onClick={() => void save()}
            >
              <FloppyDiskIcon />
            </TooltipIconButton>
          </>
        )}
        {file.kind === "report" && versions && versions.length > 1 && (
          <select
            aria-label={words.versions}
            className="max-w-full rounded-md border border-border bg-sidebar p-1 text-meta scheme-light dark:scheme-dark"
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
              className="min-h-40 flex-1 resize-none rounded-md border-transparent bg-transparent px-1 py-1 font-mono text-nested leading-relaxed shadow-none focus-visible:border-sidebar-border focus-visible:ring-0 dark:bg-transparent"
              data-bot-home-draft
              aria-label={title}
              spellCheck={false}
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
      {!readonly && (
        <div className="flex min-h-9 shrink-0 items-center justify-between gap-2 border-t border-sidebar-border px-3 py-1.5 text-meta text-muted-foreground">
          <span>{words.contentLabel}</span>
          <span role="status">
            {saving
              ? words.saving
              : dirty
                ? words.dirty
                : saved
                  ? words.saved
                  : ""}
          </span>
        </div>
      )}
    </>
  );
}
