import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import test from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { JSDOM } from "jsdom";
import { IconCredits } from "../web-local/src/components/modals/IconCredits.js";

const require = createRequire(import.meta.url);

test("distributed icon artwork has accessible credits and matching packaged notices", async () => {
  const notices = await readFile(new URL("../THIRD_PARTY_NOTICES.md", import.meta.url), "utf8");
  const builder = require("../electron-builder.desktop.cjs");
  assert.ok(builder.files.includes("THIRD_PARTY_NOTICES.md"), "installer must carry artwork notices");
  const document = new JSDOM(renderToStaticMarkup(createElement(IconCredits))).window.document;
  const disclosure = document.querySelector(".icon-credits");
  assert.ok(disclosure);
  const toggle = disclosure.querySelector("button")!;
  assert.equal(toggle.textContent, "Icon Credits");
  assert.equal(toggle.getAttribute("aria-expanded"), "false", "the credits start closed");
  assert.ok(document.getElementById(toggle.getAttribute("aria-controls")!)?.hasAttribute("inert"), "a closed list is out of reach");
  assert.match(disclosure.textContent ?? "", /vscode-icons by Roberto Huertas and contributors/);
  const links = [...disclosure.querySelectorAll("a")];
  assert.ok(links.length >= 2);
  for (const link of links) {
    assert.ok(notices.includes(link.href), `packaged notices must preserve credit source ${link.href}`);
    assert.equal(link.target, "_blank");
    assert.ok(link.relList.contains("noreferrer"));
  }
});
