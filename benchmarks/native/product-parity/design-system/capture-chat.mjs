// Measure visible released Chat controls after the paired X11 journey reaches them.
import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";

const [state, output] = process.argv.slice(2);
const childSelectors = [
  ".child-work-row", ".child-row-title", ".child-row-copy", ".child-row-state",
  ".child-row-chevron", ".child-chat-location", ".child-breadcrumb", ".child-meta",
  ".child-chat-scroll", ".child-chat-footer", ".child-work-view", ".work-question",
  ".work-question textarea",
];
const transcriptSelectors = [
  ".fm-chat .message-list", ".fm-chat .message.user", ".fm-chat .message.assistant",
  ".fm-chat .message-surface", ".fm-chat .message-body", ".fm-chat .message-footer",
  ".fm-chat .message-footer-meta", ".fm-chat .message-copy-button",
];
const states = {
  "worker-chat": [
    ".fm-ph", ".fm-ph-t", ".fm-ph > .fm-capbtn", ...transcriptSelectors,
    ".work-steps", ".work-steps-summary", ".work-step", ".work-step-line",
    ".work-request", ".work-question", ".work-question-origin", ".work-question-field > small",
    ".work-question-field > label", ".work-choice-button", ".work-question textarea",
    ".work-primary-button",
    ".turn-files", ".turn-files li > button", ".child-work-row",
  ],
  "worker-chat-header": [
    ".fm-ph", ".fm-ph-t", ".fm-ph-t .fm-chat-name", ".fm-ph-t svg", ".fm-menu",
  ],
  "worker-chat-media": [
    ".generated-images", ".generated-image", ".generated-image img",
    ".generated-image-actions", ".generated-image-actions button", ".connected-folder-file-link",
  ],
  "message-suggestions": [
    ".fm-comp", ".fm-suggests", ".fm-suggest", ".fm-field", ".composer-panel-meta",
    ".composer-model-chip",
  ],
  "model-picker": [
    ".composer-model-menu", ".composer-model-provider", ".composer-model-options button",
    ".composer-model-settings", ".composer-model-filter",
  ],
  "context-control": [
    ...transcriptSelectors,
    ".fm-chat .composer", ".composer-input-shell", ".composer-input-shell textarea",
    ".composer-panel-meta", ".conversation-context-meter", ".conversation-context-meter svg",
    ".composer-context-menu", ".composer-context-body", ".composer-context-summary",
    ".composer-context-compact",
  ],
  "agent-popover": [
    ".popover", ".popover-header", ".popover-chat-title", ".popover-capbtn",
    ".popover-header-actions", ".popover-transcript", ".agent-composer", ".composer-field",
    ".composer-field textarea", ".composer-controls", ".composer-model-chip", ".composer-action",
  ],
  "child-chat-row": childSelectors,
  "child-chat-question": childSelectors,
};
const selectors = states[["older-chat", "older-chat-steps"].includes(state) ? "worker-chat" : state];
if (!selectors) process.exit(0);
const [port] = (await readFile(join(process.env.AMPLEFILE_DESKTOP_STATE_DIR, "DevToolsActivePort"), "utf8")).split("\n");
assert.match(port, /^\d+$/);
const pages = await fetch(`http://127.0.0.1:${port}/json/list`).then(response => response.json());
const page = pages.find(page => page.type === "page" &&
  page.url.startsWith("amplefile-desktop://app/") &&
  page.url.includes("popover") === (state === "agent-popover"));
assert.ok(page, `Missing renderer for ${state}`);
const socket = new WebSocket(page.webSocketDebuggerUrl);
function measure(selectors) {
  const properties = [
    "display", "width", "height", "minWidth", "minHeight", "maxWidth", "maxHeight",
    "fontSize", "fontWeight", "lineHeight", "gap", "padding", "margin", "borderWidth",
    "borderRadius", "backgroundColor", "color", "boxShadow", "overflow", "gridTemplateColumns",
    "opacity", "textOverflow", "whiteSpace", "flexDirection", "justifyContent",
  ];
  return Object.fromEntries(selectors.map(selector => [
    selector, Array.from(document.querySelectorAll(selector), node => {
      const rect = node.getBoundingClientRect();
      const css = getComputedStyle(node);
      return {
        rect: [rect.x, rect.y, rect.width, rect.height].map(n => Math.round(n * 1000) / 1000),
        css: Object.fromEntries(properties.map(property => [property, css[property]])),
        ...(node.matches(".message-list") && {
          scroll: { width: node.clientWidth, height: node.scrollHeight, top: node.scrollTop },
        }),
      };
    }).filter(record => record.rect[2] && record.rect[3]).slice(0, 4),
  ]));
}
try {
  const records = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(Error(`Geometry capture timed out for ${state}`)), 5000);
    socket.addEventListener("open", () => socket.send(JSON.stringify({
      id: 1, method: "Runtime.evaluate",
      params: { returnByValue: true, expression: `(${measure})(${JSON.stringify(selectors)})` },
    })), { once: true });
    socket.addEventListener("error", reject, { once: true });
    socket.addEventListener("message", ({ data }) => {
      const { id, result, error } = JSON.parse(data);
      if (id !== 1) return;
      clearTimeout(timer);
      if (error || result.exceptionDetails) reject(Error(JSON.stringify(error ?? result.exceptionDetails)));
      else resolve(result.result.value);
    });
  });
  assert.ok(Object.values(records).some(matches => matches.length), `No visible ${state} controls`);
  await writeFile(output, JSON.stringify(records, null, 2) + "\n");
} finally {
  socket.close();
}
