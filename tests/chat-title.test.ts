import assert from "node:assert/strict";
import test from "node:test";

import { normalizeGeneratedConversationTitle } from "../src/shared/chat-title.js";

test("model-generated chat titles are unwrapped and kept deliberately short", () => {
  assert.equal(normalizeGeneratedConversationTitle('Title: "Audit the Web Bridge Release"'), "Audit the Web Bridge Release");
  assert.equal(normalizeGeneratedConversationTitle("## Repair automatic conversation naming\nExtra explanation"), "Repair automatic conversation naming");
  assert.equal(normalizeGeneratedConversationTitle("one two three four five six seven eight nine"), "one two three four five six seven");
  assert.equal(normalizeGeneratedConversationTitle("   "), null);
});

