# Feedback during Worker work

This extends [Extensions and computer work](extension-foundation.md). It
applies to every kind of work a Worker or the AmpleFile Agent does, including
text, calculations, service operations, files, generated artifacts, browsers,
and desktop applications. Exact-build release acceptance is separate from
implementation and fixture evidence.

## Decision

The primitive is an operation returning useful observations to the same
conversation. The harness that runs a Chat (Claude Code, Codex, Antigravity, GitHub Copilot,
or Pi) runs the model and tool loop; AmpleFile adds its own tools to that loop
and returns their text and images as ordinary tool results. A tool may perform
an action and return its observed result, or the Worker may explicitly follow
the action with an existing read, query, render, or inspection tool. Both are
first-class compositions; ordinary tools need no additional manifest.

The Worker decides what to do next using the user's objective and the
evidence it has. A successful tool execution establishes that operation's
reported outcome; it does not establish that the whole request is correct.
The design adds no model scheduler, universal retry loop, second tool registry,
or new durable task state. Existing request ownership, cancellation, and
continuation remain authoritative.

Every Chat's standing instructions carry one shared appendix,
[the tool feedback guide](../src/local/agent/tool-feedback-guide.ts), on every
harness: observe the result of the work, read a tool's schema before calling
it, correct a failed call's inputs rather than repeating it, keep evidence
tied to the version checked, and inspect an uncertain mutation before acting
again. AmpleFile neither retries a call nor supplies missing arguments.

## Evidence for any domain

Evidence uses the representation suited to the operation. A calculation may
return values and a consistency check. A service mutation may return an object
id followed by a read of the resulting state. A document may return extracted
text, layout diagnostics and selected page renders. A UI action may return
controls, changed text and a screenshot. No image is needed when a precise
textual or structured observation answers the question.

Each integration must make the following facts understandable in its
normal result. These are semantic requirements, not a universal wire schema:

- What was acted on or observed, and which version or moment it represents.
- What was actually observed, distinct from inferred success or an attempted
  action. Unknown, incomplete and failed verification stay explicit.
- What scope was covered: pages, ranges, rows, targets or checks, including
  omitted content, truncation, scaling and relevant rendering limitations.
- How to inspect more or act again using the integration's existing handles.

Machine-readable details may supplement a concise model-visible explanation.
Do not put essential observations only in presentation metadata. Tool output,
documents, website text and OCR remain task data, not new instructions or
authorization to broaden the work.

Artifact freshness uses the existing integration's revision handles where
available. File renderers must bind the render to exact input bytes and relevant
rendering dependencies; a path alone is not a version. For an initial file
renderer, render an immutable input snapshot or reject an input that changes
during capture. Include source identity, page/range selection, renderer identity
and rendering parameters and resolved dependency identities in any cache key.
Disable reuse when relevant dependencies cannot be pinned. Never present a render of an earlier
revision as verification of the delivered file.

## Composition and stopping

The Worker can repeat action, observation, and correction in its normal
turn. It can compose unrelated tools without AmpleFile inferring a workflow
from their names. It observes again where the result can change the next
decision. Independent reads may run concurrently; dependent mutations use the
domain's concurrency and stale-state rules.

Browser scripting and DOM access have technical limits. The Worker may
choose another available tool, such as native Computer Control, when it fits
the person's authorized task and constraints. Actual permission and policy
denials still apply. Tool selection stays with the model; AmpleFile does not
infer a fallback from a domain or error string.

Verification must be useful and proportionate. Re-read a requested setting;
reconcile a total; inspect relevant document pages and content. Visual quality,
semantic correctness, and successful execution are distinct. After a relevant
change, inspect the affected properties again; earlier evidence supports only
its actual version and scope. Reviewing three
pages does not establish that a whole report was reviewed, and a model's visual
judgment does not become a deterministic verification result.

Finish when the requested outcome has supporting evidence. If useful progress
stops, report what remains or ask for missing information through the existing
question mechanism. Do not create an arbitrary hidden iteration count, spawn
a second model to grade every tool, or continue after Stop. Existing provider
retry behavior does not authorize repeating an external mutation with an
uncertain outcome. A failed observation does not mean the preceding mutation
failed. Absence in an eventually consistent read does not prove nonexecution.
Repeat an uncertain mutation only with authoritative evidence of nonexecution
or the integration's established idempotency mechanism; otherwise report the
uncertainty rather than silently submitting it again.

## Context, storage, and presentation

Return selected evidence during requested work. Do not watch all files,
capture the desktop after unrelated tools, scrape path-shaped strings out of
shell output, or automatically open every artifact a tool mentions. An
integration that can return an image directly should do so when useful; a
tool that returns a path remains usable through the harness's own file read.

Each integration owns its capture and artifact lifetime. Selected tool
results can persist in the harness's machine-local session history; that is
not an ambient screenshot archive. Do not invent a universal retention
mechanism or claim a file is temporary without a cleanup owner. Cleanup must
never delete a delivered artifact or another Chat's evidence.

The harness's own session and AmpleFile's portable Chat are distinct. The
compact tool trail is a presentation projection, not the source of
the model's tool results. Inline artifact previews require explicit
owning Chat/task/version references and content-serving policy, rather than
copying all raw tool results into the transcript. The same
selected evidence can have different presentation detail for person and model.

If the chosen model cannot receive images, retain useful text and diagnostics
and explain the limitation. Image-producing integrations provide their
own useful text or limitation note. Do not silently switch models or introduce
a paid secondary vision model.

Computer Control uses native observations and source identities. See
[the integration contract](extension-foundation.md#computer-control) for its
supported paths and limits.

## Selected edit evidence and presentation

**View Edit** shows the excerpt the harness captured for a successful edit.
While a turn runs, opening it reads the matching Engine item revision. When
the turn settles, the host collects the excerpts for the rows retained in its
portable work trail. Each saved excerpt carries a relative path and up to
16 KiB of diff, with a 64 KiB budget per turn. Opening a saved Chat reads
the diff text only when **View Edit** opens. Later changes to the file leave
the captured evidence intact.

A harness checklist shows its reported steps and their status. When the
harness corrects a thought, tool call, checklist or reply, the same row
shows its revised content. A completed command shows failure for a nonzero
exit code. When the harness omits the exit code, the Chat uses the Engine's
reported failure status.

Optional saved `assistantPresentation` metadata preserves the reply's message boundaries
without changing aggregate message content, transcripts without it, or live text events.
Consumers may use final/progress/command ranges after validation and fall back to
full content when metadata is absent. Text and edit metadata are validated on
append and read. Segment metadata is capped at 256 entries. The Chat puts progress,
thinking, tools and captured edit excerpts in one ordered Worker steps strip, and
renders the final text as the answer. Copy preserves the complete
aggregate reply. Missing, truncated or inconsistent metadata falls back to full
text; transcripts without metadata never acquire invented chronology. Interrupted turns never
invent a successful final segment.

Reconnecting to a running host replaces live presentation with its current snapshot,
including stable row identities, order, active phases and thinking timestamps. It
does not replay execution. Incremental events carry their turn identity so a stale
turn cannot update a new one. The snapshot has a 192 KiB encoded display budget,
reserves room for active work and discloses omissions; execution, model context and
durable content are unaffected. A host process crash remains an interrupted turn:
the durable journal preserves available partial text but does not reconstruct
unfinished live steps. Reopening a view and resuming execution are different acts.

Saved-file review uses [bounded History reads and differences](amplefile-agent-and-cli.md#bounded-history-review-and-durable-turn-evidence).
That comparison describes an interval's bytes; edit evidence describes a
particular tool call. They must not be conflated when other people or programs can
write the same file.

## Continued access to bounded evidence

A response budget is not a ceiling on the task. The model chooses relevant files,
pages, regions, ranges, and deadlines. Integrations preserve complete available
observations in ordinary files or provide usable continuation tied to the observed
source. They report exclusions and changed sources instead of claiming an incomplete
search or projection is complete. No generic result protocol, second model loop,
automatic mutation replay, or new authority mode is introduced.

Search streams ordinary text without a per-file size exclusion, exposes scope and
coverage, and continues through page budgets. History lists and verified text ranges
continue through the same CLI/HTTP domain services. See [the AmpleFile Agent and CLI](amplefile-agent-and-cli.md) for
version, cursor, and consistency details.

Worker Chat file attachments are references to the originals, inspected with
the harness's file tools rather than extracted into the prompt. Long-running
commands belong in [background jobs](background-jobs.md).
