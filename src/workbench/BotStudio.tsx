import { useEffect, useRef, useState } from "react";
import {
  ArrowUpRightIcon,
  LockSimpleIcon,
  RobotIcon,
} from "@phosphor-icons/react";

import { commands } from "@/bindings";
import { useBotsStore } from "@/bots/bots-store";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { workbenchCopy as copy } from "@/ui-copy/workbench";
import { openBot } from "@/workbench/workbench-navigation";
import { useWorkbenchStore, type BotDraft } from "@/workbench/workbench-store";

const t = copy.bots;
const providers = Object.entries(t.providers) as Array<
  [BotDraft["provider"], string]
>;

export function BotStudio() {
  const bots = useBotsStore((state) => state.bots);
  const draft = useWorkbenchStore((state) => state.bot);
  const [preview, setPreview] = useState<BotDraft | null>(null);
  const [creating, setCreating] = useState(false);
  const [notice, setNotice] = useState("");
  const [loadError, setLoadError] = useState("");
  const heading = useRef<HTMLHeadingElement>(null);
  const pending = useRef(false);
  const save = useWorkbenchStore.getState().saveBot;

  async function reload() {
    setLoadError("");
    try {
      await useBotsStore.getState().load();
    } catch (error) {
      setLoadError(errorMessage(error));
    }
  }
  useEffect(() => {
    let mounted = true;
    void useBotsStore
      .getState()
      .load()
      .catch((error: unknown) => {
        if (mounted) setLoadError(errorMessage(error));
      });
    return () => {
      mounted = false;
    };
  }, []);

  async function create() {
    if (!preview || pending.current) return;
    pending.current = true;
    setCreating(true);
    setNotice("");
    try {
      const bot = await unwrap(
        commands.botsCreate({
          ...preview,
          color: "amber",
          model: null,
          team: null,
        }),
      );
      // The create result is authoritative; a later list failure must not tell the user that creation failed.
      useBotsStore.setState((state) => ({
        bots: [...(state.bots ?? []).filter(({ id }) => id !== bot.id), bot],
      }));
      useWorkbenchStore.getState().clearBot();
      setPreview(null);
      setNotice(t.success(bot.name));
      heading.current?.focus();
    } catch (error) {
      setNotice(errorMessage(error));
    } finally {
      setCreating(false);
      pending.current = false;
    }
  }

  return (
    <div className="wb-grid wb-grid-side">
      <section className="wb-card wb-list-card" aria-label={t.list}>
        <div className="wb-list-title">
          <h2>{t.list}</h2>
          {bots && <span>{bots.length}</span>}
        </div>
        {loadError ? (
          <div className="wb-inline-error">
            <p role="status">{loadError}</p>
            <button
              type="button"
              className="wb-button"
              onClick={() => void reload()}
            >
              {t.retry}
            </button>
          </div>
        ) : bots === null ? (
          <p className="wb-empty">{t.loading}</p>
        ) : (
          !bots.length && <p className="wb-empty">{t.empty}</p>
        )}
        <ul>
          {bots?.map((bot) => (
            <li key={bot.id}>
              <button
                type="button"
                className="wb-row"
                onClick={() => openBot(bot.id)}
                aria-label={t.open(bot.name)}
              >
                <span className="wb-kind-icon" data-state="review">
                  <RobotIcon size={20} aria-hidden />
                </span>
                <span className="wb-row-item">
                  <strong>{bot.name}</strong>
                  <small>
                    {providers.find(([id]) => id === bot.provider)?.[1] ??
                      t.unknownProvider}
                  </small>
                </span>
                <ArrowUpRightIcon size={16} aria-hidden />
              </button>
            </li>
          ))}
        </ul>
      </section>
      <section className="wb-card wb-detail wb-stack">
        <h2 ref={heading} tabIndex={-1}>
          {preview ? t.preview : t.title}
        </h2>
        {preview ? (
          <>
            <h3 className="wb-preview-title">{preview.name}</h3>
            <div className="wb-actions">
              <span className="wb-badge">{t.providers[preview.provider]}</span>
              <span className="wb-badge">{t.defaultModel}</span>
              <span className="wb-badge">{t.scope}</span>
            </div>
            <div className="wb-brief">
              <h3>{t.instructions}</h3>
              <p>{preview.instructions}</p>
            </div>
            <p className="wb-callout wb-permissions">
              <LockSimpleIcon size={20} aria-hidden />
              {t.sideEffects}
            </p>
            <div className="wb-actions">
              <button
                type="button"
                className="wb-button wb-primary"
                disabled={creating}
                onClick={() => void create()}
              >
                {creating ? t.creating : t.confirm}
              </button>
              <button
                type="button"
                className="wb-button"
                disabled={creating}
                onClick={() => {
                  setPreview(null);
                  heading.current?.focus();
                }}
              >
                {t.cancel}
              </button>
            </div>
          </>
        ) : (
          <form
            className="wb-stack"
            onSubmit={(e) => {
              e.preventDefault();
              const name = draft.name.trim();
              const instructions = draft.instructions.trim();
              if (!name || !instructions) {
                setNotice(t.blank);
                return;
              }
              setPreview({ ...draft, name, instructions });
              setNotice("");
              heading.current?.focus();
            }}
          >
            <label className="wb-field">
              <span>{t.name}</span>
              <input
                placeholder={t.namePlaceholder}
                value={draft.name}
                maxLength={48}
                onChange={(e) => save({ ...draft, name: e.target.value })}
              />
            </label>
            <label className="wb-field">
              <span>{t.provider}</span>
              <select
                value={draft.provider}
                onChange={(e) =>
                  save({
                    ...draft,
                    provider:
                      e.target.value === "chatgpt" ? "chatgpt" : "claude",
                  })
                }
              >
                {providers.map(([id, label]) => (
                  <option value={id} key={id}>
                    {label}
                  </option>
                ))}
              </select>
            </label>
            <label className="wb-field">
              <span>{t.instructions}</span>
              <textarea
                rows={7}
                placeholder={t.instructionPlaceholder}
                value={draft.instructions}
                maxLength={12000}
                onChange={(e) =>
                  save({ ...draft, instructions: e.target.value })
                }
              />
            </label>
            <div className="wb-actions">
              <button type="submit" className="wb-button wb-primary">
                {t.preview}
                <ArrowUpRightIcon size={15} aria-hidden />
              </button>
            </div>
          </form>
        )}
        {notice && (
          <p className="wb-callout" role="status">
            {notice}
          </p>
        )}
      </section>
    </div>
  );
}
