import assert from "node:assert/strict";
import { readFile, readdir } from "node:fs/promises";
import { join } from "node:path";
import test from "node:test";
import { JSDOM } from "jsdom";
import { readFileManagerWindowSource } from "./support/file-manager-source.js";

const root = process.cwd();
const [app, fileManager, chatPanel, messages, workTrail, activity, panes, settingsModal, styles, identity, desktopMain, localServer, activityDot] = await Promise.all([
  read("web-local/src/App.tsx"),
  readFileManagerWindowSource(),
  read("web-local/src/components/chat/ChatPanel.tsx"),
  read("web-local/src/components/chat/messages.tsx"),
  read("web-local/src/lib/chat-work-trail.ts"),
  read("web-local/src/components/chat/activity.tsx"),
  Promise.all([read("web-local/src/components/panes/connectedFolderPanes.tsx"), read("web-local/src/components/panes/AiProvidersPane.tsx"), read("web-local/src/components/panes/ModelDefaultsPane.tsx")]).then((sources) => sources.join("\n")),
  read("web-local/src/components/modals/DesktopSettingsModal.tsx"),
  Promise.all([read("web-local/src/styles.css"), read("web-local/src/components/chat/work-steps.css")]).then((sources) => sources.join("\n")),
  read("web-local/src/lib/connected-folder-identity.ts"),
  read("desktop/src/main.ts"),
  readLocalApi(),
  read("web-local/src/components/chrome/ActivityDot.tsx"),
]);
const [panelStyles, popoverStyles, workStepStyles, fileManagerTokens, appearanceHook] = await Promise.all([
  read("web-local/src/components/file-manager/file-manager.css"),
  read("web-local/src/popover/popover.css"),
  read("web-local/src/components/chat/work-steps.css"),
  read("web-local/src/components/file-manager/file-manager-tokens.css"),
  read("web-local/src/hooks/useApplicationAppearance.ts"),
]);

test("mid-turn Enter steers the running turn; ⌘Enter queues one visible, cancellable draft the app sends on settle", () => {
  // Plain Enter while a turn runs delivers the text through Pi's steering
  // queue (the agent reads it after its current step) and shows it as a
  // mid-turn user message; if the turn settles first (409) it becomes the
  // queued draft. ⌘/Ctrl+Enter holds the draft as a dashed queued bubble;
  // further Enters append; the queued draft fires through the ordinary send
  // path when the turn settles; Stop and the bubble's cancel return it to the
  // composer ahead of any newer text. The app holds the
  // queued draft (every window shows it and the app sends it when the turn
  // ends, never after a Stop); a window holds it only while its own turn has
  // not been accepted yet.
  assert.match(chatPanel, /void steerMessage\(content\);/);
  assert.match(chatPanel, /body: \{ content, delivery: "steer", requestId, userMessageId \}/);
  assert.match(chatPanel, /caught instanceof ApiError && caught\.status === 409/);
  assert.match(chatPanel, /event\.metaKey \|\| event\.ctrlKey \|\| pendingSendRef\.current \|\| fixtureMode/);
  assert.match(localServer, /body\.delivery === "steer"/);
  assert.match(localServer, /await client\.steer\(input\.content\);/);
  assert.match(chatPanel, /const next = queueSync\.append\(content\);/);
  assert.match(chatPanel, /if \(queueSync\.applyEvent\(data\)\) publishQueue\(\);/);
  assert.match(chatPanel, /\/queue`, \{\s*method: "PUT",/);
  // Cancel is ordered after any queue write still in flight, so a late write
  // cannot re-queue a cancelled message, and its echo is ignored meanwhile.
  assert.match(chatPanel, /const cancel = queueWritesRef\.current\.catch\(\(\) => undefined\)\s*\.then\(\(\) => api<\{ revision: number \}>\(path, \{ method: "DELETE" \}\)\);/);
  assert.match(chatPanel, /const \{ content, needsDelete \} = queueSync\.cancel\(\);/);
  assert.match(chatPanel, /addressedConnectedFolderIds: addressedFolderIds\(next, mentionFolders\)/);
  assert.match(chatPanel, /if \(data\.type === "queued_message"\)/);
  // A window never sends the message itself while its own queue writes or Cancel are unanswered.
  assert.match(chatPanel, /if \(running \|\| workState\.work\?\.canStop \|\| !queuedSend \|\| queuedOnServer \|\| queueUnsettled \|\| lifecycleView !== "active"\) return;/);
  assert.match(chatPanel, /className="queued-send-row"/);
  assert.match(chatPanel, /aria-label="Cancel Queued Message"/);
  assert.match(chatPanel, /returnQueuedSendToComposer\(\);\s*\n\s*if \(pendingSendRef\.current\)/);
  assert.match(styles, /\.queued-send-bubble \{/);
});

test("file previews and raw files go through connected-folder-policy routes", () => {
  // The preview endpoint reads a bounded head under the same path policy as
  // every entry route, declines binary and oversized content with a reason,
  // and images ride the existing same-origin raw-file route.
  assert.match(localServer, /file-preview\$\//);
  assert.match(localServer, /getConnectedFolderFilePreview\(connectedFolder\.connectedFolderRoot, path\)/);
  return readFileSyncLike("web-local/src/lib/raw-file.ts").then((source) => {
    // A blob URL carries the session header and stays inside the renderer's
    // img-src/frame-src policy, which a direct local API URL would not.
    assert.match(source, /apiUrl\(`\/api\/connected-folders\/\$\{connectedFolderId\}\/raw-file\?path=/);
    assert.match(source, /getSessionHeaders/);
    assert.match(source, /URL\.createObjectURL/);
  });
});

function readFileSyncLike(relativePath: string): Promise<string> {
  return readFile(join(root, relativePath), "utf8");
}

test("Files exposes folder creation and naming uses in-app UI", () => {
  // Connected Folder creation lives in the right-click menu; Files has no toolbar buttons.
  assert.doesNotMatch(app, /aria-label="New [Ff]older"/);
  // One item menu for every desktop (src/shared/file-menu.ts) offers New Folder Here….
  assert.match(fileManager, /fileMenuItems\(/);
  assert.match(fileManager, /else if \(command === "new-folder"\) actions\.requestNewFolder\(/);
  assert.match(fileManager, /requestNewFolder, refresh: listing\.refresh,/);
  assert.doesNotMatch(app, /aria-label="New file"|onNewFile=/i);
  assert.doesNotMatch(`${app}\n${panes}\n${fileManager}`, /window\.prompt\s*\(/);
  assert.match(fileManager, /<TextInputModal[^>]*title="Rename"/);
});

test("Chat turns report running and settled activity without interrupting active turns", () => {
  assert.match(localServer, /state\.runningTurns\.has\(key\)/);
  // One shared activity mark labels a Connected Folder's Chat activity wherever it shows.
  assert.match(activityDot, /status === "running" \? "Working" : "New Reply"/);
  assert.match(chatPanel, /onRunningChangeRef\.current/);
  assert.match(chatPanel, /reportChatSettled\(conversationId\)/);
});

test("Chat titles come from conversation metadata, never from a caller-supplied title", () => {
  assert.doesNotMatch(chatPanel, /targetConversationTitle/);
  assert.doesNotMatch(app, /targetConversationTitle=/);
});

test("opening a past Chat never flashes the new-Chat greeting while its messages load", () => {
  assert.match(chatPanel, /const openingPastChat = !fixtureMode && Boolean\(targetConversationId\)\s*&& \(conversation\?\.id !== targetConversationId \|\| openingConversationId === targetConversationId\);/);
  assert.match(chatPanel, /\{!hasTranscript && !openingPastChat \? \(\s*<ChatEmptyState/);
  assert.match(chatPanel, /setOpeningConversationId\(selected\.id\);\s*let transcript: ChatMessage\[\];\s*try \{\s*transcript = await loadMessages\(selected\.id, true\);\s*\} finally \{\s*setOpeningConversationId\(\(current\) => current === selected\.id \? null : current\);/, "a failed load must not leave the Chat blank forever");
});

test("assistant rendering has complete Markdown chrome and Connected Folder–aware accents", () => {
  for (const contract of ["message-code-toolbar", "message-table-scroll", "message-image", "connected-folder-file-link"]) {
    assert.match(messages, new RegExp(contract));
    assert.match(styles, new RegExp(`\\.${contract}`));
  }
  const userRule = styles.match(/(?:^|\n)\.message\.user\s*\{([\s\S]*?)\}/)?.[1] ?? "";
  const userSurfaceRule = styles.match(/(?:^|\n)\.message\.user \.message-surface\s*\{([\s\S]*?)\}/)?.[1] ?? "";
  const darkUserRule = styles.match(/\.app-shell\[data-theme="dark"\] \.message\.user\s*\{([\s\S]*?)\}/)?.[1] ?? "";
  const darkUserSurfaceRule = styles.match(/\.app-shell\[data-theme="dark"\] \.message\.user \.message-surface\s*\{([\s\S]*?)\}/)?.[1] ?? "";
  for (const rule of [userSurfaceRule, darkUserSurfaceRule]) {
    assert.match(
      rule,
      /background:\s*var\(--connected-folder-accent-solid,\s*var\(--connected-folder-custom-color,\s*var\(--amplefile-blue-600\)\)\)/,
    );
    assert.match(rule, /color:\s*var\(--connected-folder-on-accent-solid,\s*var\(--connected-folder-on-primary-accent/);
    assert.doesNotMatch(rule, /linear-gradient|connected-folder-selection-accent2/);
  }
  for (const rule of [userRule, darkUserRule]) {
    assert.match(rule, /background:\s*transparent/);
    assert.match(rule, /box-shadow:\s*none/);
  }
  assert.match(messages, /<div className="message-surface">[\s\S]*?<\/div>\s*<footer className="message-footer">/);
  assert.match(styles, /\.message\.assistant \.message-footer\s*\{[^}]*justify-content:\s*flex-start/);
  const userInlineCodeRule = styles.match(/(?:^|\n)\.message\.user \.message-body code\s*\{([\s\S]*?)\}/)?.[1] ?? "";
  const darkUserInlineCodeRule = styles.match(/\.app-shell\[data-theme="dark"\] \.message\.user \.message-body code\s*\{([\s\S]*?)\}/)?.[1] ?? "";
  for (const rule of [userInlineCodeRule, darkUserInlineCodeRule]) {
    assert.match(rule, /background:\s*transparent/, "inline code must not reduce the audited on-accent text contrast");
    assert.match(rule, /color:\s*inherit/);
  }
  const darkFencedCodeRule = styles.match(/\.app-shell\[data-theme="dark"\] \.message-body \.message-code-block pre code\s*\{([\s\S]*?)\}/)?.[1] ?? "";
  assert.match(darkFencedCodeRule, /background:\s*transparent/, "dark fenced code must not inherit the inline-code highlight");
  assert.match(darkFencedCodeRule, /color:\s*inherit/);
  assert.match(chatPanel, /running \|\| requestBusy \? \(\s*<button className="send-button stop-send-button"/);
  assert.doesNotMatch(chatPanel, /chat-floating-actions|stop-chat-button/);
  assert.match(identity, /onPrimaryAccentColor:\s*readableTextColorOn\(colorOption\.color\)/);
  assert.match(identity, /"--connected-folder-on-primary-accent":\s*identity\.onPrimaryAccentColor/);
  assert.doesNotMatch(`${messages}\n${chatPanel}\n${styles}`, /message-avatar/);
  assert.doesNotMatch(activity, /Learned From/);
});



test("admitting a turn resets the Chat's event turn before anything awaits", () => {
  const admissionStart = localServer.match(/state\.runningTurns\.add\(turnKey\);[\s\S]*?const userMessageId/)?.[0] ?? "";
  assert.match(admissionStart, /state\.runningTurns\.add\(turnKey\);\s*\n[\s\S]*?resetChatEventTurn\(state, turnKey\);/);
  assert.doesNotMatch(admissionStart, /await /);
});

test("settlement prefers a persisted work trail over still-running live previews", () => {
  assert.match(chatPanel, /const hasPersistedWorkTrail = findLatestAssistantMessage\(transcript\)\?\.workTrail\?\.length/);
  assert.match(chatPanel, /if \(!keepSettledTurnArtifacts \|\| hasPersistedWorkTrail\) \{\s*\n\s*clearRuntimePreviews\(\)/);
  assert.match(localServer, /const finalText = await client\.prompt[\s\S]*?capturedWorkTrail = client\.getTurnWorkTrail\(\);\s*\n\s*promptStarted = false;/);
});



test("reasoning and real tool calls form one chronological steps strip", () => {
  // Rows keep the order events arrived in; the strip folds into a plain
  // summary once a native final reply is known; hidden reasoning keeps its duration.
  assert.match(activity, /entry\.kind === "thinking"/);
  assert.match(activity, /entry\.kind === "tool"/);
  assert.match(activity, /className="work-steps-summary"/);
  assert.match(activity, /Thinking…/);
  assert.match(activity, /Working…/);
  assert.match(activity, /Thought for \$\{formatDuration\(entry\.durationMs \?\? 0\)\}/);
  assert.match(activity, /className=\{`work-step-thought\$\{live \? " live" : ""\}`\}[\s\S]*?<ReactMarkdown/);
  assert.match(activity, /repairReasoningMarkdownArtifacts/);
  assert.match(activity, /node\.type === "text"/);
  assert.match(activity, /connectedFolderPathCandidate\(value\.slice\(root\.length \+ 1\)/);
  assert.match(chatPanel, /if \(data\.type === "tool"\)/);
  assert.match(chatPanel, /replyStarted=\{liveTurnView\.hasFinal\}/);
  assert.match(messages, /connectedFolderRoot=\{connectedFolderRoot\}/);
  assert.doesNotMatch(activity, /Brain|["']THINKING["']|Working through the request|AgentActivityEvent/);
  assert.doesNotMatch(activity, /return "Complete"/);
  assert.doesNotMatch(chatPanel, /agent-activity-toggle|agent-activity-log|>Activity</);
  assert.doesNotMatch(chatPanel, /typing-line|working-message/);
  assert.match(styles, /\.work-step-thought \{[^}]*min-width: 0;/);
  assert.match(styles, /\.work-step-thought pre \{[^}]*white-space: pre-wrap;/);
  assert.match(styles, /\.work-steps\.settled:not\(\.open\) \.work-steps-rows \{[^}]*grid-template-rows: 0fr;/);
  assert.doesNotMatch(styles, /\.runtime-preview|\.runtime-tool-|\.runtime-thinking|\.typing-line/);
});

test("step rows read at the panel's text contrast, the summary shows its whole sentence, and a command opens wrapped", () => {
  // File names, commands, thought previews, and the timer take the panel's
  // text tokens (4.5:1 or better on the panel), with a fallback for a surface
  // that has no file-manager tokens.
  assert.match(styles, /\.work-step-target \{[^}]*color: var\(--fm-text2, #[0-9a-f]{6}\);/);
  assert.match(styles, /\.work-step-target\.file \{[^}]*color: var\(--fm-link, #[0-9a-f]{6}\);/);
  assert.match(styles, /\.work-step-timer \{[^}]*color: var\(--fm-text2, #[0-9a-f]{6}\);/);
  assert.match(styles, /:root\[data-theme="dark"\] \.work-step-target,\s*:root\[data-theme="dark"\] \.work-step-timer,[^{]*\{\s*color: var\(--fm-text2, #[0-9a-f]{6}\);/);
  // Every step color is a file manager text token; only the failure red and the edit tints are literal.
  for (const literal of workStepStyles.matchAll(/^\s*(?:color|background(?:-image)?):[^;]*;/gm)) {
    if (/#a94444|#f0a1a1|#278044|#c33e3e/.test(literal[0])) continue;
    assert.match(literal[0], /var\(--(?:fm|work-step)-|transparent|none|inherit/, `${literal[0].trim()} should come from a token`);
  }
  // Step labels are medium weight in the window's text color: semibold stays with section headers.
  assert.match(workStepStyles, /\.work-step-verb \{[^}]*color: var\(--fm-text, #[0-9a-f]{6}\);\s*font-weight: 500;/);
  // The window's rows use 16px glyphs; only the two glyphs drawn at 20px alone stay scaled down.
  assert.deepEqual([...new Set(activity.match(/\b\w+20Regular\b/g))].sort(), ["Thinking20Regular", "WindowConsole20Regular"]);
  assert.doesNotMatch(styles, /\.work-step-(?:target|timer)[^{]*\{[^}]*color: #/);
  assert.match(styles, /\.work-steps-label \{[^}]*-webkit-line-clamp: 2;/);
  assert.doesNotMatch(styles, /\.work-steps-label \{[^}]*white-space: nowrap/);
  for (const sheet of [panelStyles, popoverStyles]) {
    assert.doesNotMatch(sheet, /\.work-steps-label \{[^}]*white-space: nowrap/, "no surface cuts the summary to one line");
    assert.match(sheet, /\.work-steps-summary \{[^}]*min-height: 24px;/);
    assert.doesNotMatch(sheet, /\.work-steps-summary \{[^}]*[^-]height: 24px;/);
  }
  assert.match(styles, /\.work-step-command pre \{[^}]*white-space: pre-wrap;[^}]*overflow-wrap: anywhere;/);
  assert.match(activity, /aria-expanded=\{open\} onClick=\{onToggle\}>\s*<span className=\{`work-step-verb\$\{shimmer\}`\}>/);
});

test("the panel lays a task's words out as inline text, shows a message's time with Copy, and keeps the toolbar off the panel", () => {
  const rule = (selector: string) => panelStyles.match(new RegExp(`${selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")} \\{[^}]*\\}`))?.[0] ?? "";
  const panel = ":root[data-theme] .app-shell .fm-chat .chat-panel.is-in-panel";
  // A flex task item turns a file link into its own flex item and drops it to a new line.
  assert.match(rule(`${panel} .message-body .task-list-item`), /position: relative;\s*padding-left: 22px;/);
  assert.doesNotMatch(rule(`${panel} .message-body .task-list-item`), /display: flex/);
  assert.match(rule(`${panel} .message-body .task-list-item input[type="checkbox"]`), /position: absolute;/);
  assert.doesNotMatch(rule(`${panel} .message-time`), /display: none/);
  assert.doesNotMatch(rule(`${panel} .message.user .message-footer`), /display: none/);
  assert.match(styles, /\.message-table-scroll\[data-more="end"\] \{[^}]*mask-image: linear-gradient\(90deg, #000 calc\(100% - 32px\), transparent\);/);
  assert.match(styles, /\.message-table-scroll\[data-more="both"\] \{/);
  // Table and code cards share the files card's and the History cards' corners.
  assert.match(rule(`${panel} .message-table-scroll`), /border: 0\.5px solid var\(--fm-card-line\);\s*border-radius: 10px;/);
  assert.match(rule(`${panel} .message-code-block`), /border: 0\.5px solid var\(--fm-card-line\);\s*border-radius: 10px;/);
  // Below 620px of list the search narrows first, then the folder's name.
  assert.match(panelStyles, /@container fm-main \(max-width: 620px\) \{[\s\S]*?\.fm-search \{\s*flex: 1 1000 236px;\s*\}\s*\.fm-title \{\s*flex-shrink: 1;\s*\}/);
});

test("a Chat in the panel is drawn in the window's font and greys, and a person's message is a soft tint", () => {
  // Reading Font: App Font follows the font the window is drawn in; Serif and System keep their own stacks.
  assert.match(fileManagerTokens, /:root\[data-appearance-reading-font="app"\] :is\(\.app-shell\.layout-file-manager, \.popover\) \{\s*--amplefile-reading-font: var\(--fm-font\);/);
  assert.match(appearanceHook, /root\.dataset\.appearanceReadingFont = preferences\.readingFont;/);
  // The attributes the stylesheets select are data-amplefile-font and data-amplefile-text-size.
  assert.match(appearanceHook, /root\.dataset\.amplefileFont = resolved\.font;/);
  assert.match(appearanceHook, /root\.dataset\.amplefileTextSize = preferences\.textSize;/);
  assert.match(`${styles}\n${fileManagerTokens}`, /:root\[data-amplefile-font\]/);
  assert.doesNotMatch(appearanceHook, /dataset\.ampleFile/);
  assert.match(panelStyles, /\.fm-shell :is\(h1, h2, h3\) \{\s*font-family: inherit;/);
  assert.match(panelStyles, /\.fm-chat \.composer-input-shell textarea:focus-visible \{[^}]*font-family: var\(--fm-font\);/);
  // The shared Chat styles ask for the wider app's text colors; in the panel those are the file manager's.
  assert.match(fileManagerTokens, /\.app-shell\.layout-file-manager \.fm-chat \{\s*--ui-text: var\(--fm-text\);\s*--ui-text-muted: var\(--fm-text2\);\s*--ui-text-subtle: var\(--fm-text3\);/);
  // Tinted is a soft accent tint under the window's text, in the panel, the popover, and the Appearance preview.
  assert.match(fileManagerTokens, /--fm-bubble: var\(--fm-accent-soft\);/);
  assert.match(fileManagerTokens, /--fm-bubble: color-mix\(in srgb, var\(--fm-accent\) 30%, transparent\);/);
  assert.match(panelStyles, /\.message\.user \.message-surface \{[^}]*background: var\(--fm-bubble\);\s*color: var\(--fm-text\);/);
  assert.match(popoverStyles, /\.popover-message\.user \{[^}]*background: var\(--fm-bubble\);\s*color: var\(--fm-text\);/);
  assert.doesNotMatch(`${panelStyles}\n${popoverStyles}`, /\.message\.user[^{]*\{[^}]*var\(--fm-on-accent\)/, "no message text is left in the on-accent color, in either message style");
});

test("manual restore points distinguish a new snapshot from already-covered files", () => {
  assert.match(localServer, /const created = !existingIds\.has\(checkpoint\.checkpointId\)/);
});

test("user actions retain semantic footer structure; the real cascade is exercised in application-appearance-surfaces", () => {
  assert.match(messages, /<div className="message-surface">[\s\S]*?<MarkdownMessage[\s\S]*?<\/div>\s*<footer className="message-footer">[\s\S]*?<MessageActions/);
  assert.doesNotMatch(`${messages}\n${chatPanel}`, /message-author|>You<|workerName/);
  const messageActionsSource = messages.match(/export function MessageActions[\s\S]*?(?=\nexport function TurnLanding)/)?.[0] ?? "";
  assert.doesNotMatch(messageActionsSource, /<span>\{copied \? "Copied" : "Copy"\}<\/span>/);
});

test("audited desktop and pane controls have working destinations", () => {
  assert.match(desktopMain, /About \$\{productName\}[\s\S]*?menuCommand\("open-about"\)/);
  assert.doesNotMatch(desktopMain, /About \$\{productName\}[^\n]*enabled:\s*false/);
});

async function read(relativePath: string): Promise<string> {
  return readFile(join(root, relativePath), "utf8");
}

/** The local API's source: its entry and the route modules beside it. */
async function readLocalApi(): Promise<string> {
  const modules = (await readdir(join(root, "src/local/api"))).filter((name) => name.endsWith(".ts")).sort();
  return (await Promise.all([read("src/local/server.ts"), ...modules.map((name) => read(`src/local/api/${name}`))])).join("\n");
}
