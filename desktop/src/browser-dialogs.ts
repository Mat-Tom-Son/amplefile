import { randomUUID } from "node:crypto";
import type { EventEmitter } from "node:events";
import type { Debugger, WebContents } from "electron";
import type { BrowserPageDialog } from "../../src/shared/browser.js";

/** Electron 43's own web-contents implementation receives Blink's synchronous dialog callback here.
 * Its default shows a native message box for alert/confirm and always dismisses prompt. */
export class BrowserDialogs {
  private readonly pending: Array<{ state: BrowserPageDialog; reply: (ok: boolean, value: string) => void }> = [];

  constructor(contents: WebContents, private readonly changed: () => void) {
    const emitter: EventEmitter = contents;
    emitter.removeAllListeners("-run-dialog");
    emitter.on("-run-dialog", (info, reply) => {
      const state = { id: randomUUID(), type: info.dialogType, message: info.messageText, origin: info.frame.origin,
        ...(info.dialogType === "prompt" && { defaultPrompt: info.defaultPromptText }) };
      this.pending.push({ state, reply });
      changed();
    });
    emitter.on("-cancel-dialogs", () => this.clear());
  }

  get current() { return this.pending[0]?.state; }

  answer(id: string, accept: boolean, text?: string) {
    const first = this.pending[0];
    if (!first || first.state.id !== id) throw new Error("That page dialog has closed. Read the tab again.");
    this.pending.shift();
    first.reply(accept, text ?? first.state.defaultPrompt ?? "");
    this.changed();
  }

  clear() {
    for (const dialog of this.pending.splice(0)) dialog.reply(false, "");
    this.changed();
  }
}

/** Electron replaces prompt in the main world. A page-only DOM event calls Blink's
 * native prompt in an isolated world. Both scripts have ordinary web privileges. */
export async function enablePagePrompts(cdp: Debugger, session?: string) {
  await cdp.sendCommand("Page.addScriptToEvaluateOnNewDocument", {
    worldName: "AmpleFile page prompts", runImmediately: true,
    source: `(() => {
      if (globalThis.promptListenerInstalled) return;
      globalThis.promptListenerInstalled = true;
      const nativePrompt = window.prompt.bind(window);
      document.addEventListener("amplefile-page-prompt", event => {
        const request = event.target;
        if (!(request instanceof HTMLElement) || request.tagName !== "SPAN") return;
        const answer = nativePrompt(request.getAttribute("data-message") || "", request.getAttribute("data-default") || "");
        if (answer !== null) request.setAttribute("data-answer", answer);
      }, true);
    })()`,
  }, session);
  await cdp.sendCommand("Page.addScriptToEvaluateOnNewDocument", {
    runImmediately: true,
    source: `(() => {
      window.prompt = function(message = "", initial = "") {
        const request = document.createElement("span");
        request.hidden = true;
        request.setAttribute("data-message", String(message));
        request.setAttribute("data-default", String(initial));
        document.documentElement.append(request);
        try {
          request.dispatchEvent(new Event("amplefile-page-prompt", { bubbles: true }));
          return request.getAttribute("data-answer");
        } finally { request.remove(); }
      };
    })()`,
  }, session);
}
