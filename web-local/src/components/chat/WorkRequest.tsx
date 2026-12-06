import { useId, useRef, useState } from "react";
import { readQuestionDraft, writeQuestionDraft, clearQuestionDraft } from "../../lib/question-drafts.js";
import type { WorkQuestionView, WorkRequestView } from "../../../../src/shared/request-presentation";

import { acceptsCustomAnswer, runtimeAnswer, runtimeOptionValue, type RuntimeQuestion, type RuntimeAnswers } from "../../../../src/shared/runtime-question";
import { api, errorText } from "../../lib/api";
import type { ChatMessage } from "../../types";

export async function openWorkFile(connectedFolderId: string, path: string): Promise<void> {
  if (window.ampleFileDesktop?.ampleFileAgent?.openResultFile) {
    await window.ampleFileDesktop.ampleFileAgent.openResultFile(connectedFolderId, path);
  } else window.dispatchEvent(new window.CustomEvent("amplefile:open-result-file", { detail: { connectedFolderId, path } }));
}

export function interruptedReply(messages: readonly ChatMessage[], taskId?: string) {
  return taskId ? messages.find(message => message.role === "assistant" && message.turnId === taskId && message.interruption)?.interruption : undefined;
}

export function WorkRequest({ work, error, busy, act, refresh, onOpenFile = openWorkFile, showStop = true, showProgress = true, messages = [] }: {
  work: WorkRequestView | null; error: string | null; busy: boolean;
  act: (action: "answer" | "stop" | "continue", body?: Record<string, unknown>) => Promise<boolean>;
  refresh: () => Promise<void>;
  onOpenFile?: (connectedFolderId: string, path: string) => void | Promise<void>;
  messages?: readonly ChatMessage[];
  showStop?: boolean; showProgress?: boolean;
}) {
  const [fileError, setFileError] = useState<string | null>(null);
  const reply = interruptedReply(messages, work?.taskId);
  const sameOutcome = Boolean(reply && (work?.state === "failed" || work?.state === "stopped"));
  // A limit, a lost result, or a failed follow-up is about the request itself.
  // The work projection has a single detail field for both request and turn errors.
  const requestDetail = work?.detail && (!sameOutcome || work.canContinue ||
    /^(This request reached|A background job|The selected result|The follow-up)/.test(work.detail)) ? work.detail : null;
  const summary = work?.result?.summary;
  const showSummary = summary && !(work?.result?.files.length && summary === "Files from the completed work.") && !messages.some(message => message.role === "assistant" && message.turnId === work?.taskId && message.content.trim() === summary.trim());
  const showStatus = showProgress && !sameOutcome && work && (work.state !== "done" || work.hadQuestions || work.children.length || work.result?.files.length || showSummary);
  const showStopButton = showStop && work?.canStop;
  const visible = work && (showStatus || showStopButton || requestDetail || work.canContinue || work.runtimeQuestions?.length || work.questionCount || work.children.length || work.checklist?.length || work.result?.files.length || showSummary);
  if (!visible && !error) return null;
  return <section className="work-request" aria-label="Work progress" aria-busy={busy} tabIndex={-1}>
    {work && visible ? <>
      {showStatus || showStopButton ? <div className="work-status-line">
        {showStatus ? <><span className={`work-status-dot state-${work.state}`} aria-hidden="true" />
        <span>{work.label}</span></> : null}
        {showStopButton ? <button type="button" className="work-text-button" disabled={busy} onClick={() => void act("stop")}>Stop</button> : null}
      </div> : null}
      {requestDetail ? <p className="work-detail">{requestDetail}</p> : null}
      {work.canContinue ? <button className="work-primary-button" type="button" disabled={busy} onClick={() => void act("continue")}>Continue with Saved Results</button> : null}
      {work.checklist?.length ? <ol className="work-checklist" aria-label={`Checklist, ${work.checklist.filter((item) => item.status === "done").length} of ${work.checklist.length} done`}>
        {work.checklist.map((item, index) => <li key={`${index}:${item.text}`} className={`work-checklist-item is-${item.status}`}>
          <span className="work-checklist-mark" aria-hidden="true">{item.status === "done" ? "✓" : item.status === "doing" ? "•" : ""}</span>
          <span>{item.text}</span>
          {item.status === "doing" ? <span className="visually-hidden"> (in progress)</span> : item.status === "done" ? <span className="visually-hidden"> (done)</span> : null}
        </li>)}
      </ol> : null}
      {work.runtimeQuestions?.map(question => <RuntimeQuestionForm key={question.requestId} question={question}
        from={work.owner.connectedFolderName ?? (work.owner.connectedFolderId ? "Worker" : "AmpleFile Agent")}
        url={`/api/${work.owner.connectedFolderId ? "connected-folders/" + encodeURIComponent(work.owner.connectedFolderId) : "amplefile-agent"}/conversations/${encodeURIComponent(work.owner.conversationId)}/runtime-questions`}
        taskId={work.taskId} onAnswered={refresh} />)}
      {work.questions.map((question) => <WorkQuestion key={`${question.id}:${question.state}`} question={question} busy={busy} answer={(text) => act("answer", { questionId: question.id, answer: text })} />)}
      {work.questionCount > work.questions.length ? <p className="work-detail">{work.questionCount - work.questions.length} more questions follow these answers.</p> : null}
      {work.children.length ? <details className="work-details">
        <summary>Work Across {work.children.length === 1 ? "Another Worker" : `${work.children.length} Workers`}</summary>
        <ul>{work.children.map((child) => <li key={child.requestId}><span>{child.title}</span><span>{child.label}</span></li>)}</ul>
      </details> : null}
      {work.result && (showSummary || work.result.files.length > 0) ? <div className="work-result">
        {showSummary ? <p className="work-result-summary">{work.result.summary}</p> : null}
        {work.result.files.length ? <ul className="work-result-files" aria-label="Result Files">{work.result.files.map((file) => <li key={`${file.connectedFolderId}:${file.path}`}>
          <button type="button" className="work-file-button" onClick={() => { setFileError(null); void Promise.resolve().then(() => onOpenFile(file.connectedFolderId, file.path)).catch((caught) => setFileError(caught instanceof Error ? caught.message : "Could not open this file.")); }} title={`${file.connectedFolderName} · ${file.path}`}>
            <span>{file.path.split("/").at(-1)}</span><small>{file.connectedFolderName} · Open File</small>
          </button>
        </li>)}</ul> : null}
      </div> : null}
    </> : null}
    {error ? <p className="work-error" role="alert">{error} <button className="work-text-button" type="button" onClick={() => void refresh()}>Refresh</button></p> : null}
    {fileError ? <p className="work-error" role="alert">{fileError}</p> : null}
  </section>;
}

function WorkQuestion({ question, busy, answer }: { question: WorkQuestionView; busy: boolean; answer: (text: string) => Promise<boolean> }) {
  return <WorkQuestionCard from={question.from} busy={busy} reason={question.reason} canAnswer={question.canAnswer}
    fields={[{ id: question.id, question: question.text, options: (question.options ?? []).map(label => ({ label })) }]}
    recorded={question.state === "recorded" ? question.answer ?? "" : undefined}
    submit={answers => answer(String(answers[question.id]))} />;
}

export function RuntimeQuestionForm({ question, from, url, taskId, fixture, onAnswered }: {
  question: RuntimeQuestion; from: string; url: string; taskId?: string; fixture?: boolean; onAnswered: () => void;
}) {
  async function submit(answers: RuntimeAnswers) {
    if (!fixture) await api(url, { method: "POST", body: { requestId: question.requestId, answers, ...(taskId ? { taskId } : {}) } });
    onAnswered();
    return true;
  }
  return <WorkQuestionCard from={from} fields={question.questions} draftScope={JSON.stringify(taskId ? [url, taskId, question.requestId] : [url, question.requestId])} submit={submit} />;
}

type QuestionField = RuntimeQuestion["questions"][number];
type Answer = string | string[];

/** Both request lanes use the same question card. An Engine request can require
 * several answers in one response, so its choices stay editable until submission. */
export function WorkQuestionCard({ from, fields, draftScope, recorded, busy = false, canAnswer = true, reason, submit }: {
  from: string; fields: QuestionField[]; draftScope?: string; recorded?: string;
  busy?: boolean; canAnswer?: boolean; reason?: string;
  submit: (answers: Record<string, Answer>) => Promise<boolean>;
}) {
  const inputId = useId();
  const formRef = useRef<HTMLFormElement>(null);
  const pending = useRef(false);
  const [sending, setSending] = useState(false);
  const [sent, setSent] = useState(false);
  const [error, setError] = useState("");
  const draftKey = (id: string) => draftScope ? JSON.stringify([draftScope, id]) : id;
  const [drafts, setDrafts] = useState<Record<string, Answer>>(() => Object.fromEntries(fields.map(field => {
    const stored = readQuestionDraft(draftKey(field.id));
    if (stored && draftScope) {
      try {
        const value: unknown = JSON.parse(stored);
        if (typeof value === "string" || (Array.isArray(value) && value.every(item => typeof item === "string"))) return [field.id, value];
      } catch { /* Start with the question's original answer. */ }
    }
    return [field.id, draftScope ? field.initialAnswer ?? "" : stored];
  })));
  const disabled = busy || sending || sent || !canAnswer;
  const instant = fields.length === 1 && !fields[0]!.multiSelect;
  function edit(id: string, value: Answer) {
    setDrafts(previous => ({ ...previous, [id]: value }));
    writeQuestionDraft(draftKey(id), draftScope ? JSON.stringify(value) : String(value));
    setError("");
  }
  function resolve(field: QuestionField): Answer | undefined {
    if (recorded !== undefined) return recorded;
    const value = drafts[field.id] ?? "";
    if (draftScope) return runtimeAnswer(field, value);
    return typeof value === "string" && value.trim() ? value : undefined;
  }
  const answers = Object.fromEntries(fields.map(field => [field.id, resolve(field)]));
  const incomplete = fields.some(field => field.required !== false && answers[field.id] === undefined);
  async function send(values: Record<string, Answer | undefined>) {
    if (disabled || pending.current) return;
    const form = formRef.current;
    const container = form?.closest<HTMLElement>(".work-request");
    const fallback = form?.closest<HTMLElement>(".message-list, .popover-transcript");
    pending.current = true;
    setSending(true);
    setError("");
    try {
      if (await submit(Object.fromEntries(Object.entries(values).filter((entry): entry is [string, Answer] => entry[1] !== undefined)))) {
        for (const field of fields) clearQuestionDraft(draftKey(field.id));
        setDrafts({});
        setSent(true);
        window.requestAnimationFrame(() => {
          if (document.activeElement === document.body || form?.contains(document.activeElement)) (container?.isConnected ? container : fallback)?.focus({ preventScroll: true });
        });
      }
    } catch (caught) { setError(errorText(caught)); }
    finally { pending.current = false; setSending(false); }
  }
  return <form ref={formRef} className="work-question" aria-busy={sending || busy}
    onSubmit={event => { event.preventDefault(); if (!incomplete) void send(answers); }}>
    <span className="work-question-origin">{from} asks</span>
    {fields.map((field, index) => {
      const id = inputId + "-" + index;
      const value = drafts[field.id];
      const choices = Array.isArray(value) ? value : [];
      const custom = recorded === undefined && acceptsCustomAnswer(field);
      return <div className="work-question-field" key={field.id} role="group" aria-labelledby={id + "-label"}>
        {field.header && <small>{field.header}</small>}
        <label id={id + "-label"} htmlFor={custom ? id : undefined}>{field.question}</label>
        {recorded !== undefined ? <blockquote className="work-saved-answer" tabIndex={0} aria-label="Your saved answer">{recorded}</blockquote> : <>
          {field.multiSelect && (field.minSelections ?? 1) > 1 && <small>Choose at least {field.minSelections}.</small>}
          {!!field.options.length && <div className="work-question-choices" role="group" aria-label="Choices">
            {field.options.map(option => {
              const key = draftScope ? runtimeOptionValue(option) : option.label;
              const selected = choices.includes(key);
              return <button key={key} type="button" className="work-choice-button" disabled={disabled}
                aria-pressed={instant ? undefined : selected} onClick={() => {
                  if (instant) void send({ [field.id]: key });
                  else edit(field.id, field.multiSelect ? (selected ? choices.filter(item => item !== key) : [...choices, key]) : [key]);
                }}>{option.label}{option.description && <small>{option.description}</small>}{option.preview && <code>{option.preview}</code>}</button>;
            })}
          </div>}
          {custom && <textarea id={id} rows={2} value={typeof value === "string" ? value : ""} onChange={event => edit(field.id, event.target.value)}
            placeholder={field.options.length ? "Or write your own answer" : "Your answer"} disabled={sent || sending} />}
        </>}
      </div>;
    })}
    {reason && <p className="work-detail">{reason}</p>}
    {error && <p className="work-error" role="alert">{error}</p>}
    <button type="submit" className="work-primary-button" disabled={disabled || incomplete}>
      {sent ? "Answer Sent" : busy || sending ? "Sending…" : recorded !== undefined ? "Continue with Saved Answer" : "Send Answer"}
    </button>
  </form>;
}
