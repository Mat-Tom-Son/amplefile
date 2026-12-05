/**
 * What AmpleFile adds to every Pi session it starts itself: its own small
 * Extensions, and the resource paths a host names.
 */
import { createCodemodeExtension, createToolSearchExtension } from "@earendil-works/pi-coding-agent";
import type { ResolvedPiRuntime } from "./pi-runtime-config.js";
import { toolInputFeedbackExtension } from "./tool-input-feedback.js";
import { reservedPathSearchExtension } from "./reserved-path-search.js";
import { ampleFileRolePreambleExtension, type AmpleFileSessionRole } from "./role-preamble.js";

/** A Chat session names its role, which opens each request with that role instead of Pi's coding preamble. */
export function sessionResourceOptions(runtime: ResolvedPiRuntime, role?: AmpleFileSessionRole) {
  return {
    extensionFactories: [
      { name: "tool_input_feedback", builtin: true, factory: toolInputFeedbackExtension },
      { name: "amplefile_reserved_path_search", builtin: true, factory: reservedPathSearchExtension },
      ...(role ? [{ name: "amplefile_role", builtin: true, factory: ampleFileRolePreambleExtension(role) }] : []),
      { name: "codemode", builtin: true, replaceable: true, factory: createCodemodeExtension() },
      { name: "tool_search", builtin: true, replaceable: true, factory: createToolSearchExtension() },
    ],
    ...(runtime.config.additionalExtensionPaths?.length ? { additionalExtensionPaths: runtime.config.additionalExtensionPaths } : {}),
    ...(runtime.config.additionalSkillPaths?.length ? { additionalSkillPaths: runtime.config.additionalSkillPaths } : {}),
  };
}
