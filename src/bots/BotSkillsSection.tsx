import { useEffect, useRef, useState } from "react";
import { open as pickFolder } from "@tauri-apps/plugin-dialog";
import { BookOpenTextIcon } from "@phosphor-icons/react";
import { PlusIcon, XIcon } from "@/components/icons/line-icons";
import { toast } from "sonner";

import { commands } from "@/bindings";
import { BotConfigRow } from "@/bots/BotConfigRow";
import { DetailRow } from "@/bots/DetailSection";
import {
  botToolsIpc,
  type ManagedSkill,
  type SkillPreview,
} from "@/bots/tools/bot-tools-ipc";
import { ToolShelf, ToolShelfRow } from "@/bots/tools/ToolShelf";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Switch } from "@/components/ui/switch";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

export function BotSkillsSection({
  botId,
  inline = false,
}: {
  botId: string;
  inline?: boolean;
}) {
  return <Skills key={botId} botId={botId} inline={inline} />;
}

function Skills({ botId, inline }: { botId: string; inline: boolean }) {
  const [skills, setSkills] = useState<ManagedSkill[] | null>(null);
  const [loadError, setLoadError] = useState(false);
  const [open, setOpen] = useState(false);
  const [pending, setPending] = useState(false);
  const [preview, setPreview] = useState<{
    skill: SkillPreview;
    source?: string;
  } | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const detailTrigger = useRef<HTMLButtonElement>(null);
  const text = copy.bots.skills;

  useEffect(() => {
    let current = true;
    botToolsIpc
      .skills(botId)
      .then((found) => {
        if (current) setSkills(found);
      })
      .catch((error: unknown) => {
        if (!current) return;
        setLoadError(true);
        toast.error(text.loadFailed, { description: errorMessage(error) });
      });
    return () => {
      current = false;
    };
  }, [botId, text.loadFailed]);

  async function choose() {
    if (pending) return;
    setPending(true);
    setProblem(null);
    try {
      const source = await pickFolder({ directory: true, multiple: false });
      if (typeof source !== "string") return;
      const skill = await botToolsIpc.previewSkill(botId, source);
      setPreview({ skill, source });
    } catch (error) {
      toast.error(text.previewFailed, { description: errorMessage(error) });
    } finally {
      setPending(false);
    }
  }

  async function inspect(name: string) {
    if (pending) return;
    setPending(true);
    setProblem(null);
    try {
      const skill = await botToolsIpc.inspectSkill(botId, name);
      setPreview({ skill });
    } catch (error) {
      toast.error(text.previewFailed, { description: errorMessage(error) });
    } finally {
      setPending(false);
    }
  }

  async function install() {
    if (pending || !preview?.source) return;
    setPending(true);
    setProblem(null);
    try {
      setSkills(
        await botToolsIpc.installSkill(
          botId,
          preview.source,
          preview.skill.name,
          preview.skill.digest,
        ),
      );
      setLoadError(false);
      setPreview(null);
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setPending(false);
    }
  }

  async function toggle(name: string, enabled: boolean) {
    if (pending) return;
    setPending(true);
    try {
      setSkills(await botToolsIpc.setSkillEnabled(botId, name, enabled));
    } catch (error) {
      toast.error(text.toggleFailed, { description: errorMessage(error) });
    } finally {
      setPending(false);
    }
  }

  async function remove(name: string) {
    if (pending) return;
    setPending(true);
    try {
      await unwrap(commands.botsSkillRemove(botId, name));
      setSkills((previous) => previous?.filter((s) => s.name !== name) ?? null);
      setPreview(null);
    } catch (error) {
      toast.error(text.removeFailed, { description: errorMessage(error) });
    } finally {
      setPending(false);
    }
  }

  const addButton = (
    <Button variant="default" disabled={pending} onClick={() => void choose()}>
      <PlusIcon />
      {text.add}
    </Button>
  );
  const list = loadError ? (
    <p role="alert" className="text-ui text-destructive">
      {text.loadFailed}
    </p>
  ) : skills === null ? (
    <p className="text-ui text-muted-foreground">{text.loading}</p>
  ) : skills.length === 0 ? (
    <p className="rounded-md bg-card/50 px-3 py-2 text-nested text-muted-foreground">
      {text.none}
    </p>
  ) : inline ? (
    <ul
      aria-label={text.title}
      className="grid min-w-0 divide-y divide-sidebar-border overflow-hidden rounded-md border border-sidebar-border bg-card/50"
    >
      {skills.map((skill) => (
        <ToolShelfRow
          key={skill.name}
          icon={<BookOpenTextIcon />}
          label={skill.name}
          info={skill.enabled ? text.enabled : text.disabled}
          onOpen={() => void inspect(skill.name)}
          action={
            <Switch
              size="sm"
              checked={skill.enabled}
              disabled={pending}
              aria-label={text.activeLabel(skill.name)}
              onCheckedChange={(enabled) => void toggle(skill.name, enabled)}
            />
          }
        />
      ))}
    </ul>
  ) : (
    <ul aria-label={text.title} className="grid min-w-0 gap-1.5">
      {skills.map((skill) => (
        <DetailRow
          key={skill.name}
          title={skill.name}
          subtitle={`${skill.enabled ? text.enabled : text.disabled} · ${skill.description}`}
          action={
            <div className="flex items-center gap-2">
              <Button
                variant="ghost"
                size="xs"
                disabled={pending}
                aria-label={text.previewLabel(skill.name)}
                onClick={() => void inspect(skill.name)}
              >
                {text.preview}
              </Button>
              <Switch
                size="sm"
                checked={skill.enabled}
                disabled={pending}
                aria-label={text.activeLabel(skill.name)}
                onCheckedChange={(enabled) => void toggle(skill.name, enabled)}
              />
              <TooltipIconButton
                label={text.removeLabel(skill.name)}
                disabled={pending}
                onClick={() => void remove(skill.name)}
              >
                <XIcon />
              </TooltipIconButton>
            </div>
          }
        />
      ))}
    </ul>
  );

  return (
    <>
      {inline ? (
        <ToolShelf
          title={text.title}
          add={text.add}
          count={skills?.length}
          disabled={pending}
          onAdd={() => void choose()}
        >
          {list}
        </ToolShelf>
      ) : (
        <>
          <BotConfigRow
            label={text.title}
            summary={
              skills === null
                ? text.loading
                : text.assigned(skills.filter((skill) => skill.enabled).length)
            }
            onClick={() => setOpen(true)}
          />
          <Dialog open={open} onOpenChange={setOpen}>
            <DialogContent className="max-h-[90dvh] overflow-y-auto sm:max-w-lg">
              <DialogHeader>
                <DialogTitle>{text.title}</DialogTitle>
                <DialogDescription>{text.hint}</DialogDescription>
              </DialogHeader>
              {list}
              <DialogFooter>
                <Button variant="outline" onClick={() => setOpen(false)}>
                  {text.close}
                </Button>
                {addButton}
              </DialogFooter>
            </DialogContent>
          </Dialog>
        </>
      )}
      {preview && (
        <Dialog
          open
          onOpenChange={(value) => !value && !pending && setPreview(null)}
        >
          <DialogContent
            className="max-h-[90dvh] overflow-y-auto sm:max-w-2xl"
            onCloseAutoFocus={(event) => {
              if (!preview.source && detailTrigger.current?.isConnected) {
                event.preventDefault();
                detailTrigger.current.focus();
              }
            }}
          >
            <DialogHeader>
              <DialogTitle>
                {preview.source ? text.reviewTitle : preview.skill.name}
              </DialogTitle>
              <DialogDescription>
                {preview.source
                  ? text.reviewHint(preview.skill.name)
                  : text.inspectHint}
              </DialogDescription>
            </DialogHeader>
            <section className="min-w-0 space-y-2" aria-label={text.files}>
              <p className="text-meta font-medium text-muted-foreground">
                {text.files}
              </p>
              <ul className="max-h-24 overflow-y-auto rounded-md border border-border px-2.5 py-2 font-mono text-meta">
                {preview.skill.files.map((file) => (
                  <li key={file} className="break-all">
                    {file}
                  </li>
                ))}
              </ul>
            </section>
            <section className="min-w-0 space-y-2" aria-label={text.markdown}>
              <p className="text-meta font-medium text-muted-foreground">
                {text.markdown}
              </p>
              <pre className="max-h-[40vh] overflow-auto rounded-md border border-border bg-muted/40 p-3 text-meta break-words whitespace-pre-wrap">
                {preview.skill.markdown}
              </pre>
            </section>
            {problem && (
              <p role="alert" className="text-meta text-destructive">
                {problem}
              </p>
            )}
            <DialogFooter>
              {inline && !preview.source && (
                <Button
                  size="sm"
                  variant="ghost"
                  disabled={pending}
                  onClick={() => void remove(preview.skill.name)}
                >
                  {text.remove}
                </Button>
              )}
              <Button
                variant="outline"
                disabled={pending}
                onClick={() => setPreview(null)}
              >
                {preview.source ? text.cancel : text.close}
              </Button>
              {preview.source && (
                <Button disabled={pending} onClick={() => void install()}>
                  {text.install}
                </Button>
              )}
            </DialogFooter>
          </DialogContent>
        </Dialog>
      )}
    </>
  );
}
