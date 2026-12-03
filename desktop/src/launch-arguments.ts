import { normalizeAmpleFileCliRequestId } from "../../src/local/cli/protocol.js";

/**
 * How a launch of the AmpleFile executable says what it is for: a CLI
 * request, the context inspector, or a person opening the app. The entry
 * bootstrap (desktop/src/bootstrap.ts) reads these before it loads the rest of
 * the app, so this module imports nothing heavier than the CLI protocol's id
 * check.
 */

const cliRequestArgument = "--amplefile-cli-request";

export interface AmpleFileCliInstanceData {
  kind: "amplefile-cli";
  requestId: string;
}

export type AmpleFileSecondInstanceIntent =
  | { kind: "cli"; requestId: string }
  | { kind: "cli-invalid"; reason: string }
  | { kind: "inspect-context" }
  | { kind: "gui" };

/**
 * Classifies a second-instance launch by cause. Only a genuine interactive
 * relaunch may surface or focus the window — docs/product-model.md: a headless
 * CLI request must coexist with the running desktop app and avoid opening or
 * stealing focus from the interactive window. The shim relaunches this
 * executable for every request, so any launch that carries CLI shape —
 * instance data stamped "amplefile-cli", or the request argument in argv —
 * stays headless even when its request id is missing or mangled in transit.
 */
export function ampleFileSecondInstanceIntent(
  argv: readonly string[],
  additionalData: unknown,
): AmpleFileSecondInstanceIntent {
  try {
    const requestId = ampleFileCliRequestIdFromInstanceData(additionalData) ?? ampleFileCliRequestIdFromArgv(argv);
    if (requestId) return { kind: "cli", requestId };
  } catch (error) {
    return { kind: "cli-invalid", reason: error instanceof Error ? error.message : String(error) };
  }
  if (isCliShapedLaunch(argv, additionalData)) {
    return { kind: "cli-invalid", reason: "The CLI launch carried no usable request id." };
  }
  if (ampleFileInspectContextFromArgv(argv) || (additionalData && typeof additionalData === "object"
    && (additionalData as Record<string, unknown>).kind === "amplefile-inspect-context")) {
    return { kind: "inspect-context" };
  }
  return { kind: "gui" };
}

export function ampleFileInspectContextFromArgv(argv: readonly string[]): boolean {
  return argv.includes("--amplefile-inspect-context");
}

function isCliShapedLaunch(argv: readonly string[], additionalData: unknown): boolean {
  if (additionalData && typeof additionalData === "object" && !Array.isArray(additionalData)
    && (additionalData as Record<string, unknown>).kind === "amplefile-cli") {
    return true;
  }
  return argv.some((argument) => argument === cliRequestArgument || argument.startsWith(`${cliRequestArgument}=`));
}

export function ampleFileCliRequestIdFromArgv(argv: readonly string[]): string | null {
  let requestId: string | null = null;
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index] ?? "";
    let candidate: string | null = null;
    if (argument === cliRequestArgument) {
      candidate = argv[index + 1] ?? "";
      index += 1;
    } else if (argument.startsWith(`${cliRequestArgument}=`)) {
      candidate = argument.slice(cliRequestArgument.length + 1);
    }
    if (candidate === null) continue;
    if (requestId !== null) throw new Error(`${cliRequestArgument} may be provided only once.`);
    requestId = normalizeAmpleFileCliRequestId(candidate);
  }
  return requestId;
}

export function ampleFileCliRequestIdFromInstanceData(value: unknown): string | null {
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  const record = value as Record<string, unknown>;
  if (record.kind !== "amplefile-cli" || typeof record.requestId !== "string") return null;
  return normalizeAmpleFileCliRequestId(record.requestId);
}

export function ampleFileCliInstanceData(requestId: string | null, inspectContext = false): AmpleFileCliInstanceData | { kind: "amplefile-gui" | "amplefile-inspect-context" } {
  return requestId
    ? { kind: "amplefile-cli", requestId: normalizeAmpleFileCliRequestId(requestId) }
    : { kind: inspectContext ? "amplefile-inspect-context" : "amplefile-gui" };
}
