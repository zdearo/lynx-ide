import { useRef, useState, type FormEvent } from "react";
import {
  ArrowUpRightIcon,
  CompassIcon,
  GitBranchIcon,
  PlusIcon,
} from "@phosphor-icons/react";

import { useTeamStore } from "@/team/team-store";
import { workbenchCopy as copy } from "@/ui-copy/workbench";
import {
  canActivate,
  emptyMission,
  missionMarkdown,
  missionNoteName,
  normalizeMission,
  type Mission,
  type MissionInput,
  type WorktreeChoice,
} from "@/workbench/workbench-domain";
import { openNote } from "@/workbench/workbench-navigation";
import { useWorkbenchStore } from "@/workbench/workbench-store";
import { WorktreeSelect } from "@/workbench/WorktreeSelect";

const t = copy.missions;

function Brief({
  input,
  tree,
}: {
  input: MissionInput;
  tree?: WorktreeChoice;
}) {
  return (
    <>
      <p className="wb-provenance">
        <GitBranchIcon size={15} aria-hidden />
        {tree ? `${tree.project} / ${tree.branch}` : t.scopeMissing}
      </p>
      <div className="wb-brief">
        <h3>{t.objective}</h3>
        <p>{input.objective}</p>
      </div>
      <div className="wb-brief">
        <h3>{t.boundary}</h3>
        <p>{input.boundary}</p>
      </div>
    </>
  );
}

export function Missions({
  worktrees,
  selected,
}: {
  worktrees: WorktreeChoice[];
  selected: string | null;
}) {
  const missions = useWorkbenchStore((state) => state.missions);
  const defaultPath =
    worktrees.find((tree) => tree.path === selected)?.path ??
    worktrees[0]?.path ??
    "";
  const [id, setId] = useState<string | null>(() => {
    const last = useWorkbenchStore.getState().lastEdit;
    return last === "new" ? null : (last ?? missions[0]?.id ?? null);
  });
  const mission = missions.find((item) => item.id === id);
  const initial =
    useWorkbenchStore.getState().edits[id ?? "new"] ??
    mission ??
    emptyMission(defaultPath);
  const [draft, setDraft] = useState<MissionInput>(initial);
  const [criteria, setCriteria] = useState(initial.checks.join("\n"));
  const [preview, setPreview] = useState<MissionInput | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [saving, setSaving] = useState(false);
  const [notice, setNotice] = useState("");
  const heading = useRef<HTMLHeadingElement>(null);
  const pending = useRef(false);
  const editable = !mission || mission.state === "draft";
  const notes = useTeamStore((state) => state.notes);
  const notesLoaded = useTeamStore((state) => state.loaded);
  const worktree = mission?.worktree;
  const shipTree = worktrees.find((tree) => tree.path === worktree);
  const ready = mission
    ? !mission.checks.some((_, index) => !mission.checked.includes(index))
    : false;
  const handoffNote =
    mission && mission.state !== "draft" ? missionMarkdown(mission) : null;
  const liveNote = notes.find(
    (note) =>
      note.worktree === worktree && note.name === mission?.publication?.name,
  );
  const noteConflict = Boolean(
    mission?.publication &&
    notesLoaded &&
    liveNote?.body !== mission.publication.body,
  );
  const noteCurrent = Boolean(
    handoffNote &&
    liveNote?.body === handoffNote &&
    mission?.publication?.body === handoffNote,
  );
  const rawDraft = {
    ...draft,
    worktree: draft.worktree || defaultPath,
    checks: criteria.split("\n"),
  };

  function select(item: Mission | null) {
    setId(item?.id ?? null);
    const next =
      useWorkbenchStore.getState().edits[item?.id ?? "new"] ??
      item ??
      emptyMission(defaultPath);
    setDraft(next);
    setCriteria(next.checks.join("\n"));
    setPreview(null);
    setNotice("");
    setDeleting(false);
    if (window.matchMedia("(max-width: 700px)").matches)
      heading.current?.focus();
  }

  function keepDraft(input: MissionInput, lines = criteria) {
    setDraft(input);
    setCriteria(lines);
    useWorkbenchStore.getState().editMission(id, {
      ...input,
      worktree: input.worktree || defaultPath,
      checks: lines.split("\n"),
    });
  }

  function persist(input: MissionInput) {
    const next = useWorkbenchStore.getState().saveMission(id, input);
    if (!next) {
      setNotice(t.limit);
      return null;
    }
    setId(next);
    return next;
  }

  function save(event: FormEvent) {
    event.preventDefault();
    if (!draft.title.trim()) {
      setNotice(t.invalid);
      return;
    }
    if (persist(rawDraft)) setNotice(t.saved);
  }

  function activate() {
    if (!preview || !canActivate(preview, worktrees)) return;
    const createdId = persist(preview);
    if (!createdId) return;
    useWorkbenchStore.getState().transitionMission(createdId, "active");
    setPreview(null);
    setNotice("");
    heading.current?.focus();
  }

  async function publish() {
    if (
      !mission ||
      !shipTree ||
      !handoffNote ||
      noteCurrent ||
      noteConflict ||
      pending.current
    )
      return;
    pending.current = true;
    setSaving(true);
    setNotice("");
    const name = missionNoteName(mission);
    try {
      const result = await useTeamStore
        .getState()
        .saveNote(
          shipTree.path,
          name,
          mission.publication?.body ?? null,
          handoffNote,
          { pinToMap: false },
        );
      if (result === "saved") {
        useWorkbenchStore
          .getState()
          .markPublished(mission.id, { name, body: handoffNote });
        setNotice(t.noteSaved);
      } else setNotice(result === "conflict" ? t.conflict : t.publishFailed);
    } catch {
      setNotice(t.publishFailed);
    } finally {
      pending.current = false;
      setSaving(false);
    }
  }

  return (
    <div className="wb-grid wb-grid-side">
      <section className="wb-card wb-list-card" aria-label={t.list}>
        <div className="wb-list-title">
          <h2>{t.list}</h2>
          <button
            type="button"
            className="wb-button"
            disabled={saving}
            onClick={() => select(null)}
          >
            <PlusIcon size={14} aria-hidden />
            {t.new}
          </button>
        </div>
        {!missions.length && <p className="wb-empty">{t.none}</p>}
        <ul>
          {missions.map((item) => (
            <li key={item.id}>
              <button
                type="button"
                className="wb-row"
                aria-current={item.id === id ? "true" : undefined}
                disabled={saving}
                onClick={() => select(item)}
              >
                <span
                  className="wb-kind-icon"
                  data-state={item.state === "complete" ? "done" : "review"}
                >
                  <CompassIcon size={20} aria-hidden />
                </span>
                <span className="wb-row-item">
                  <strong>{item.title}</strong>
                  <small>
                    {worktrees.find(({ path }) => path === item.worktree)
                      ?.branch ?? copy.unknown}
                  </small>
                </span>
                <span className="wb-badge">{t[item.state]}</span>
              </button>
            </li>
          ))}
        </ul>
      </section>
      <section className="wb-card wb-detail wb-stack">
        <h2 ref={heading} tabIndex={-1}>
          {preview
            ? t.previewHeading
            : editable
              ? (mission?.title ?? t.new)
              : mission.title}
        </h2>
        {preview ? (
          <>
            <h3 className="wb-preview-title">{preview.title}</h3>
            <Brief
              input={preview}
              tree={worktrees.find(({ path }) => path === preview.worktree)}
            />
            <div className="wb-brief">
              <h3>{t.checklist}</h3>
              <ul className="wb-criteria">
                {preview.checks.map((check, i) => (
                  <li key={i}>{check}</li>
                ))}
              </ul>
            </div>
            <p className="wb-callout">{t.permission}</p>
            <div className="wb-actions">
              <button
                type="button"
                className="wb-button wb-primary"
                onClick={activate}
              >
                {t.activate}
              </button>
              <button
                type="button"
                className="wb-button"
                onClick={() => {
                  setPreview(null);
                  heading.current?.focus();
                }}
              >
                {t.cancel}
              </button>
            </div>
          </>
        ) : editable ? (
          <form className="wb-stack" onSubmit={save}>
            <label className="wb-field">
              <span>{t.title}</span>
              <input
                value={draft.title}
                placeholder={t.titlePlaceholder}
                maxLength={56}
                onChange={(e) => keepDraft({ ...draft, title: e.target.value })}
              />
            </label>
            <WorktreeSelect
              choices={worktrees}
              value={rawDraft.worktree}
              change={(path) => keepDraft({ ...draft, worktree: path })}
            />
            <label className="wb-field">
              <span>{t.objective}</span>
              <textarea
                rows={3}
                value={draft.objective}
                placeholder={t.objectivePlaceholder}
                maxLength={4000}
                onChange={(e) =>
                  keepDraft({ ...draft, objective: e.target.value })
                }
              />
            </label>
            <label className="wb-field">
              <span>{t.boundary}</span>
              <textarea
                rows={3}
                value={draft.boundary}
                placeholder={t.boundaryPlaceholder}
                maxLength={1500}
                onChange={(e) =>
                  keepDraft({ ...draft, boundary: e.target.value })
                }
              />
            </label>
            <label className="wb-field">
              <span>{t.checklist}</span>
              <textarea
                rows={3}
                value={criteria}
                placeholder={t.checksPlaceholder}
                maxLength={3612}
                onChange={(e) => keepDraft(draft, e.target.value)}
                aria-describedby="wb-check-help"
              />
            </label>
            <p id="wb-check-help" className="wb-field-hint">
              {t.checksHelp}
            </p>
            <div className="wb-actions">
              <button
                type="button"
                className="wb-button wb-primary"
                onClick={() => {
                  if (!canActivate(rawDraft, worktrees)) {
                    setNotice(t.invalid);
                    return;
                  }
                  setNotice("");
                  setPreview(normalizeMission(rawDraft));
                  heading.current?.focus();
                }}
              >
                {t.preview}
              </button>
              <button type="submit" className="wb-button">
                {t.save}
              </button>
              <span className="wb-field-hint">{t.autosaved}</span>
              {mission && !deleting && (
                <button
                  type="button"
                  className="wb-button wb-quiet"
                  onClick={() => setDeleting(true)}
                >
                  {t.delete}
                </button>
              )}
            </div>
            {mission && deleting && (
              <div className="wb-actions">
                <button
                  type="button"
                  className="wb-button"
                  onClick={() => {
                    useWorkbenchStore.getState().removeDraft(mission.id);
                    select(null);
                  }}
                >
                  {t.deleteConfirm}
                </button>
                <button
                  type="button"
                  className="wb-button wb-quiet"
                  onClick={() => setDeleting(false)}
                >
                  {t.deleteCancel}
                </button>
              </div>
            )}
          </form>
        ) : (
          <>
            <span
              className="wb-badge"
              data-state={mission.state === "complete" ? "done" : "working"}
            >
              {t[mission.state]}
            </span>
            <Brief input={mission} tree={shipTree} />
            <fieldset className="wb-brief">
              <legend>
                <strong>{t.checklist}</strong>
              </legend>
              <ul className="wb-checks">
                {mission.checks.map((check, index) => (
                  <li key={index}>
                    <label>
                      <input
                        type="checkbox"
                        checked={mission.checked.includes(index)}
                        disabled={mission.state !== "active"}
                        onChange={(e) =>
                          useWorkbenchStore
                            .getState()
                            .setCheck(mission.id, index, e.target.checked)
                        }
                      />
                      <span>{check}</span>
                    </label>
                  </li>
                ))}
              </ul>
            </fieldset>
            {mission.state === "active" && (
              <div className="wb-actions">
                <button
                  type="button"
                  className="wb-button wb-primary"
                  disabled={!ready || saving}
                  onClick={() =>
                    useWorkbenchStore
                      .getState()
                      .transitionMission(mission.id, "complete")
                  }
                >
                  {t.finish}
                </button>
                {!ready && <span className="wb-field-hint">{t.checkNext}</span>}
              </div>
            )}
            {shipTree && (
              <div className="wb-actions">
                <button
                  type="button"
                  className="wb-button"
                  onClick={() => {
                    useWorkbenchStore
                      .getState()
                      .navigate("review", shipTree.path);
                    document.querySelector(".wb-scroll")?.scrollTo(0, 0);
                    document
                      .querySelector<HTMLElement>(".wb-heading h1")
                      ?.focus();
                  }}
                >
                  {t.review}
                  <ArrowUpRightIcon size={14} aria-hidden />
                </button>
              </div>
            )}
            <div className="wb-callout wb-note">
              <span className="wb-kicker">{t.note}</span>
              <p>
                {noteConflict
                  ? liveNote
                    ? t.conflict
                    : t.noteMissing
                  : noteCurrent
                    ? t.inSync
                    : t.noteHint}
              </p>
              <div className="wb-actions">
                {!noteCurrent && !noteConflict && (
                  <button
                    type="button"
                    className="wb-button"
                    disabled={!shipTree || saving}
                    onClick={() => void publish()}
                  >
                    {mission.publication ? t.update : t.publish}
                  </button>
                )}
                {liveNote && (
                  <button
                    type="button"
                    className="wb-button"
                    disabled={!shipTree || saving}
                    onClick={() => openNote(mission.worktree, liveNote.name)}
                  >
                    {t.openNote}
                    <ArrowUpRightIcon size={14} aria-hidden />
                  </button>
                )}
              </div>
            </div>
          </>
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
