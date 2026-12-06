import { useId, useRef, useState } from "react";
import { readQuestionDraft, writeQuestionDraft, clearQuestionDraft } from "../../lib/question-drafts.js";
import type { WorkQuestionView, WorkRequestView } from "../../../../src/shared/request-presentation";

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
  const visible = work && (showStatus || showStopButton || requestDetail || work.canContinue || work.questionCount || work.children.length || work.checklist?.length || work.result?.files.length || showSummary);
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
  const inputId = useId();
  const formRef = useRef<HTMLFormElement>(null);
  const [draft, setDraft] = useState(() => readQuestionDraft(question.id));
  const [sent, setSent] = useState(false);
  async function send(text = question.state === "recorded" ? question.answer ?? "" : draft) {
    const form = formRef.current;
    const container = form?.closest<HTMLElement>(".work-request");
    const fallback = form?.closest<HTMLElement>(".message-list, .popover-transcript");
    if (await answer(text)) {
      clearQuestionDraft(question.id); setSent(true); setDraft("");
      window.requestAnimationFrame(() => {
        if (document.activeElement === document.body || form?.contains(document.activeElement)) (container?.isConnected ? container : fallback)?.focus({ preventScroll: true });
      });
    }
  }
  return <form ref={formRef} className="work-question" onSubmit={(event) => { event.preventDefault(); if (question.canAnswer && !busy && !sent) void send(); }}>
    <span className="work-question-origin">{question.from} asks</span>
    <label htmlFor={question.state === "open" ? inputId : undefined}>{question.text}</label>
    {question.state === "recorded" ? <blockquote className="work-saved-answer" tabIndex={0} aria-label="Your saved answer">{question.answer}</blockquote>
      : <>
        {question.options?.length ? <div className="work-question-choices" role="group" aria-label="Choices">
          {question.options.map((option) => <button key={option} type="button" className="work-choice-button"
            disabled={busy || sent || !question.canAnswer} onClick={() => void send(option)}>{option}</button>)}
        </div> : null}
        <textarea id={inputId} rows={2} value={draft} onChange={(event) => { setDraft(event.target.value); writeQuestionDraft(question.id, event.target.value); }} placeholder={question.options?.length ? "Or write your own answer" : "Your answer"} disabled={sent} />
      </>}
    {question.reason ? <p className="work-detail">{question.reason}</p> : null}
    <button type="submit" className="work-primary-button" disabled={busy || sent || !question.canAnswer || (question.state === "open" && !draft.trim())}>
      {sent ? "Answer Sent" : busy ? "Sending…" : question.state === "recorded" ? "Continue with Saved Answer" : "Send Answer"}
    </button>
  </form>;
}
