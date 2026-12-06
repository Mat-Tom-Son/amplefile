ObjC.import("Foundation");
ObjC.import("stdlib");

var ACT_UNAVAILABLE_MESSAGE = "Open AmpleFile to run this command. Act commands need the AmpleFile app running.";
var ACT_MAX_MESSAGE_FILE_BYTES = 16777216;
var MAX_WAIT_SECONDS = 2592000;

function run(rawArguments) {
  const argumentsList = Array.from(rawArguments);
  const scriptDirectory = argumentsList.shift();
  const fileManager = $.NSFileManager.defaultManager;
  const json = argumentsList.includes("--json");
  let exitCode = 1;

  try {
    const configuredAppPath = environmentValue("AMPLEFILE_CLI_APP");
    const bundledAppPaths = [
      `${scriptDirectory}/../MacOS/AmpleFile`,
      `${scriptDirectory}/../MacOS/AmpleFile Local Smoke`,
    ];
    const appPath = configuredAppPath || bundledAppPaths.find((path) => fileManager.fileExistsAtPath($(path))) || bundledAppPaths[0];
    if (!fileManager.fileExistsAtPath($(appPath))) {
      throw cliFailure("unavailable", 6, `AmpleFile executable was not found at ${appPath}. Open AmpleFile and add the command again in Settings → Command Line.`);
    }

    const homeDirectory = environmentValue("HOME") || ObjC.unwrap($.NSHomeDirectory());
    const configuredStateRoot = environmentValue("AMPLEFILE_CLI_STATE_DIR");
    const defaultStateName = appPath.endsWith("/AmpleFile Local Smoke") ? "AmpleFile Local Smoke" : "AmpleFile";
    const stateRoot = configuredStateRoot || `${homeDirectory}/Library/Application Support/${defaultStateName}`;
    const cliRoot = `${stateRoot}/cli`;
    createDirectory(`${cliRoot}/requests`);
    createDirectory(`${cliRoot}/responses`);

    const timeoutValue = environmentValue("AMPLEFILE_CLI_TIMEOUT_MS");
    const timeoutMs = timeoutValue ? Number(timeoutValue) : 1800000;
    if (!Number.isSafeInteger(timeoutMs) || timeoutMs < 100) {
      throw usageFailure("AMPLEFILE_CLI_TIMEOUT_MS must be an integer of at least 100.");
    }

    const context = { fileManager, appPath, cliRoot, timeoutMs };

    if (isActCommand(argumentsList)) {
      // Every act family other than the content-free reads rides the
      // separately versioned act lane and requires the per-launch token the
      // running app minted.
      const actToken = readActToken(cliRoot);
      if (!actToken) throw cliFailure("unavailable", 6, ACT_UNAVAILABLE_MESSAGE);
      const waitPlan = parseWaitCommand(argumentsList);
      if (waitPlan) {
        exitCode = waitPlan.group === "automations"
          ? runAutomationWaitLoop(context, waitPlan, actToken)
          : runWaitLoop(context, waitPlan, actToken);
      } else {
        const prepared = prepareActArguments(argumentsList);
        const outcome = performRequest(context, prepared.argv, actToken, prepared.payload, prepared.requestId);
        emitOutcome(outcome);
        exitCode = outcome.exitCode;
      }
    } else {
      const outcome = performRequest(context, argumentsList, null, null);
      emitOutcome(outcome);
      exitCode = outcome.exitCode;
    }
  } catch (error) {
    if (error && typeof error.exitCode === "number") exitCode = error.exitCode;
    const message = error instanceof Error ? error.message : String(error);
    const code = error && typeof error.code === "string" ? error.code : "failure";
    writeHandle($.NSFileHandle.fileHandleWithStandardError, json
      ? `${JSON.stringify({ ok: false, error: { code, message } }, null, 2)}\n`
      : `AmpleFile: ${message}\n`);
  }

  $.exit(exitCode);
}

/** Leading positionals decide the lane; content-bearing act reads (status, result, search) are act-lane too. */
function isActCommand(argumentsList) {
  // Help for any family is content-free and works without the app running.
  if (argumentsList.includes("--help") || argumentsList.includes("-h")) return false;
  const positional = argumentsList.filter((token) => token !== "--json");
  const group = positional[0] || "";
  const actGroups = ["chat", "chats", "files", "agent", "history", "search", "automations", "recently-deleted", "requests", "jobs", "worktrees", "receipts"];
  if (actGroups.includes(group)) return true;
  return group === "connected-folders" && positional[1] !== "list";
}

function parseWaitCommand(argumentsList) {
  const [group, verb, ...options] = argumentsList.filter(token => token !== "--json");
  if (!["chat", "agent", "automations"].includes(group) || verb !== "wait") return null;
  const allowed = group === "automations" ? ["--automation", "--run", "--timeout"] : ["--task", "--parent-task", "--timeout"];
  if (group === "chat") allowed.push("--connected-folder");
  const values = new Map();
  for (let index = 0; index < options.length; index += 1) {
    const [name, ...inline] = options[index].split("=");
    if (!allowed.includes(name)) throw usageFailure(`Unknown option for ${group} wait: ${name}. Run 'amplefile help ${group}' for usage.`);
    if (values.has(name)) throw usageFailure(`${name} may be provided only once.`);
    const value = inline.length ? inline.join("=") : options[++index];
    if (!value || value.startsWith("--")) throw usageFailure(`Provide a value for ${name}.`);
    values.set(name, value);
  }
  const timeoutSeconds = Number(values.get("--timeout") || 3600);
  if (!Number.isInteger(timeoutSeconds) || timeoutSeconds < 1 || timeoutSeconds > MAX_WAIT_SECONDS) {
    throw usageFailure(`--timeout must be an integer between 1 and ${MAX_WAIT_SECONDS} seconds.`);
  }
  const plan = { group, timeoutSeconds, json: argumentsList.includes("--json") };
  if (group === "automations") {
    if (!values.has("--automation") || !values.has("--run")) throw usageFailure("Provide --automation <id> and --run <id> from automations run.");
    return Object.assign(plan, { automation: values.get("--automation"), run: values.get("--run") });
  }
  if (group === "chat" && !values.has("--connected-folder")) throw usageFailure("Provide --connected-folder <id-or-name> for the Chat.");
  if (!values.has("--task")) throw usageFailure(`Provide --task <id> from ${group} send.`);
  return Object.assign(plan, { connectedFolder: values.get("--connected-folder"), task: values.get("--task"), parentTask: values.get("--parent-task") });
}

function runWaitLoop(context, plan, actToken) {
  // The task id pins a request; follow its later turns as well, so an
  // earlier reply can never read as completion of outstanding work.
  // The loop settles on two things and says which: the turn reached a
  // terminal state (then the result is printed), or the task is waiting on
  // an answer (then the status document with its `waiting` field is
  // printed, exit 0). A parent never sits on a child's question.
  // A wait run by a parent's own turn names that turn (--parent-task), and so does every read it makes: the host
  // records the child turn as delivered to that parent only for a read attributed to it.
  const scopeArgv = (plan.group === "chat" ? ["--connected-folder", plan.connectedFolder] : [])
    .concat(plan.parentTask ? ["--parent-task", plan.parentTask] : []);
  const statusArgv = [plan.group, "status"].concat(scopeArgv, ["--task", plan.task, "--json"]);
  const deadline = Date.now() + plan.timeoutSeconds * 1000;
  for (;;) {
    const status = performRequest(context, statusArgv, actToken, null);
    if (status.exitCode !== 0) {
      emitOutcome(status);
      return status.exitCode;
    }
    const waitState = parseReplyJson(status.stdout)?.data?.waitState;
    if (waitState === "waiting") {
      if (plan.json) {
        emitOutcome(status);
        return 0;
      }
      const humanStatus = performRequest(context, statusArgv.slice(0, -1), actToken, null);
      emitOutcome(humanStatus);
      return humanStatus.exitCode;
    }
    if (waitState === "settled") break;
    if (waitState !== "running") throw protocolFailure("AmpleFile returned an unreadable task status.");
    if (Date.now() >= deadline) {
      throw cliFailure("timeout", 7, `${plan.group} wait timed out after ${plan.timeoutSeconds}s. Run the same wait again to keep following the work.`);
    }
    $.NSThread.sleepForTimeInterval(2);
  }
  const resultArgv = [plan.group, "result"].concat(scopeArgv, ["--task", plan.task]);
  if (plan.json) resultArgv.push("--json");
  const result = performRequest(context, resultArgv, actToken, null);
  emitOutcome(result);
  return result.exitCode;
}

function runAutomationWaitLoop(context, plan, actToken) {
  // Each poll is one quick status read, so nothing holds the app while the
  // run's own steps use the amplefile command. The loop ends when the run
  // settles and prints that status; a run that did not succeed exits 1.
  const statusArgv = ["automations", "status", "--automation", plan.automation, "--run", plan.run, "--json"];
  const deadline = Date.now() + plan.timeoutSeconds * 1000;
  for (;;) {
    const status = performRequest(context, statusArgv, actToken, null);
    if (status.exitCode !== 0) {
      emitOutcome(status);
      return status.exitCode;
    }
    const run = parseReplyJson(status.stdout)?.data?.run;
    if (!run || !["queued", "running", "settled"].includes(run.state)) throw protocolFailure("AmpleFile returned an unreadable Automation run status.");
    if (run.state === "settled") {
      const shown = plan.json ? status : performRequest(context, statusArgv.slice(0, -1), actToken, null);
      emitOutcome(shown);
      if (shown.exitCode !== 0) return shown.exitCode;
      return run.outcome === "success" ? 0 : 1;
    }
    if (Date.now() >= deadline) {
      throw cliFailure("timeout", 7, `automations wait timed out after ${plan.timeoutSeconds}s. Run the same wait again to keep following the work.`);
    }
    $.NSThread.sleepForTimeInterval(2);
  }
}

/**
 * Rewrites --message-file <path> into a bounded payload the host can trust,
 * and checks the caller's own --request-id. That id names the act, not the
 * request file: it stays in argv, where the host reads it, and every try
 * still travels as its own request with its own answer.
 */
function prepareActArguments(argumentsList) {
  const argv = [];
  let payload = null;
  let requestId = null;
  for (let index = 0; index < argumentsList.length; index += 1) {
    const token = argumentsList[index];
    if (token === "--request-id" || token.startsWith("--request-id=")) {
      const value = token === "--request-id" ? argumentsList[index + 1] : token.slice("--request-id=".length);
      if (token === "--request-id") index += 1;
      if (requestId) throw usageFailure("--request-id may be provided only once.");
      requestId = normalizedRequestId(value);
      argv.push("--request-id", requestId);
      continue;
    }
    if (token !== "--message-file") {
      argv.push(token);
      continue;
    }
    const path = argumentsList[index + 1];
    index += 1;
    if (!path) throw usageFailure("--message-file requires a path.");
    if (payload) throw usageFailure("--message-file may be provided only once.");
    const text = readText(resolvePath(path));
    const byteLength = ObjC.unwrap($(text).dataUsingEncoding($.NSUTF8StringEncoding).length);
    if (byteLength > ACT_MAX_MESSAGE_FILE_BYTES) {
      throw usageFailure(`--message-file exceeds ${ACT_MAX_MESSAGE_FILE_BYTES} bytes.`);
    }
    payload = { messageFile: text };
    argv.push("--message-from-payload");
  }
  return { argv, payload, requestId };
}

/** The broker's request id form: a UUID, lowercased (uuidgen prints capitals). */
function normalizedRequestId(value) {
  const normalized = String(value || "").trim().toLowerCase();
  if (!/^[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(normalized)) {
    throw usageFailure("--request-id must be a UUID, such as one uuidgen prints.");
  }
  return normalized;
}

function readActToken(cliRoot) {
  const path = `${cliRoot}/act-token.json`;
  if (!$.NSFileManager.defaultManager.fileExistsAtPath($(path))) return null;
  try {
    const record = JSON.parse(readText(path));
    if (record.version !== 1 || typeof record.actToken !== "string") return null;
    if (!/^[A-Za-z0-9_-]{16,256}$/.test(record.actToken)) return null;
    return record.actToken;
  } catch (error) {
    return null;
  }
}

function performRequest(context, argv, actToken, payload, actRequestId) {
  const fileManager = context.fileManager;
  // Every try is its own request file with its own answer, so a caller only
  // ever reads the answer to the request it sent. A caller's --request-id
  // names the act inside argv instead; the host journals the act under it.
  const requestId = ObjC.unwrap($.NSUUID.UUID.UUIDString).toLowerCase();
  const requestPath = `${context.cliRoot}/requests/${requestId}.json`;
  const responsePath = `${context.cliRoot}/responses/${requestId}.json`;
  let temporaryRequestPath = `${context.cliRoot}/requests/${requestId}.${ObjC.unwrap($.NSUUID.UUID.UUIDString).toLowerCase()}.tmp`;

  try {
    const request = actToken
      ? {
          protocolVersion: 3,
          lane: "act",
          id: requestId,
          argv: argv,
          cwd: ObjC.unwrap(fileManager.currentDirectoryPath),
          createdAt: new Date().toISOString(),
          actToken: actToken,
        }
      : {
          protocolVersion: 1,
          id: requestId,
          argv: argv,
          cwd: ObjC.unwrap(fileManager.currentDirectoryPath),
          createdAt: new Date().toISOString(),
        };
    if (actToken && payload) request.payload = payload;
    writeText(temporaryRequestPath, JSON.stringify(request));
    if (!fileManager.moveItemAtPathToPathError($(temporaryRequestPath), $(requestPath), null)) {
      throw new Error("AmpleFile CLI request could not be committed. Check that AmpleFile’s profile is writable, then try again.");
    }
    temporaryRequestPath = "";
    return awaitResponse(context, requestId, requestPath, responsePath, actToken ? actRequestId || requestId : null);
  } finally {
    for (const path of [temporaryRequestPath, requestPath, responsePath]) {
      if (path && fileManager.fileExistsAtPath($(path))) fileManager.removeItemAtPathError($(path), null);
    }
  }
}

/**
 * Hands the committed request id to the app and waits for its answer.
 * `actId` is the id an act is journaled under, named when the wait runs out.
 */
function awaitResponse(context, requestId, requestPath, responsePath, actId) {
  const fileManager = context.fileManager;
  const task = $.NSTask.alloc.init;
  task.executableURL = $.NSURL.fileURLWithPath($(context.appPath));
  task.arguments = $(["--amplefile-cli-request", requestId]);
  // The command's output is the response's alone. The executable this starts
  // can be the app itself, which prints its own diagnostics and may outlive
  // the command (a headless host's idle grace, or the window opened
  // meanwhile), so it gets none of the caller's streams, as from the Dock.
  const nullDevice = $.NSFileHandle.fileHandleWithNullDevice;
  task.standardInput = nullDevice;
  task.standardOutput = nullDevice;
  task.standardError = nullDevice;
  if (!task.launchAndReturnError(null)) throw cliFailure("unavailable", 6, "AmpleFile could not launch. Open the app and add the command again in Settings → Command Line.");

  const started = Date.now();
  // The broker moves the request as soon as it accepts it. Long-running acts
  // keep their full response deadline after that point.
  const pickupMs = Math.min(10000, context.timeoutMs);
  while (!fileManager.fileExistsAtPath($(responsePath))) {
    // A launch that hands the id to the running app exits 0, and the wait
    // goes on. One that failed leaves no app to answer, so the wait ends,
    // unless its answer landed just before it exited.
    const failure = task.running ? "" : launchFailure(task);
    if (failure) {
      if (fileManager.fileExistsAtPath($(responsePath))) break;
      throw cliFailure("unavailable", 6, actId
        ? `AmpleFile ${failure} before answering act ${actId}. 'amplefile receipts show --id ${actId}' tells whether it ran.`
        : `AmpleFile ${failure} before answering CLI request ${requestId}.`);
    }
    const elapsed = Date.now() - started;
    if ((elapsed >= pickupMs && fileManager.fileExistsAtPath($(requestPath))) || elapsed >= context.timeoutMs) {
      const waited = elapsed >= context.timeoutMs ? context.timeoutMs : pickupMs;
      // An act may still run after this wait ends; its receipt says whether it did.
      throw transportTimeout(actId
        ? `AmpleFile did not answer act ${actId} within ${waited} ms. 'amplefile receipts show --id ${actId}' tells whether it ran.`
        : `AmpleFile did not answer CLI request ${requestId} within ${waited} ms. Open AmpleFile and check for a dialog, then try again.`);
    }
    $.NSThread.sleepForTimeInterval(0.05);
  }

  const response = parseReplyJson(readText(responsePath));
  if (response?.protocolVersion !== 1) throw protocolFailure("AmpleFile returned an unsupported CLI response version.");
  if (response.id !== requestId) throw protocolFailure("AmpleFile returned a CLI response with the wrong request id.");
  if (!Number.isInteger(response.exitCode) || response.exitCode < 0 || response.exitCode > 8) throw protocolFailure("AmpleFile returned an invalid CLI exit code.");
  if (typeof response.stdout !== "string" || typeof response.stderr !== "string") throw protocolFailure("AmpleFile returned unreadable CLI output.");
  return response;
}

function parseReplyJson(text) {
  try { return JSON.parse(text); }
  catch { throw protocolFailure("AmpleFile returned unreadable JSON."); }
}

function protocolFailure(message) {
  return cliFailure("protocolError", 8, `${message} Add the command again from the running app in Settings → Command Line.`);
}

/** How a launched executable that is no longer running failed, or "" when it exited 0. */
function launchFailure(task) {
  // NSTaskTerminationReasonUncaughtSignal (JXA reads the enum as a string):
  // the status is the signal's number.
  if (Number(task.terminationReason) === 2) return `was stopped by signal ${task.terminationStatus}`;
  return task.terminationStatus === 0 ? "" : `exited with status ${task.terminationStatus}`;
}

function emitOutcome(outcome) {
  writeHandle($.NSFileHandle.fileHandleWithStandardOutput, outcome.stdout);
  writeHandle($.NSFileHandle.fileHandleWithStandardError, outcome.stderr);
}

function resolvePath(path) {
  if (path.startsWith("/")) return path;
  const cwd = ObjC.unwrap($.NSFileManager.defaultManager.currentDirectoryPath);
  return `${cwd}/${path}`;
}

function usageFailure(message) {
  return cliFailure("usage", 2, `${message}\nRun 'amplefile help' for usage.`);
}

function transportTimeout(message) {
  return cliFailure("timeout", 124, message);
}

function cliFailure(code, exitCode, message) {
  const error = new Error(message);
  error.code = code;
  error.exitCode = exitCode;
  return error;
}

function environmentValue(name) {
  const value = $.NSProcessInfo.processInfo.environment.objectForKey($(name));
  const unwrapped = ObjC.unwrap(value);
  return typeof unwrapped === "string" ? unwrapped.trim() : "";
}

function createDirectory(path) {
  if (!$.NSFileManager.defaultManager.createDirectoryAtPathWithIntermediateDirectoriesAttributesError(
    $(path),
    true,
    $.NSDictionary.dictionary,
    null,
  )) {
    throw new Error(`AmpleFile CLI directory could not be created at ${path}.`);
  }
}

function writeText(path, text) {
  const data = $(text).dataUsingEncoding($.NSUTF8StringEncoding);
  if (!data.writeToFileAtomically($(path), true)) throw new Error(`AmpleFile CLI request could not be written at ${path}.`);
}

function readText(path) {
  const value = $.NSString.stringWithContentsOfFileEncodingError($(path), $.NSUTF8StringEncoding, null);
  if (!value) throw new Error(`AmpleFile CLI file could not be read at ${path}.`);
  return ObjC.unwrap(value);
}

function writeHandle(handle, text) {
  if (!text) return;
  handle.writeData($(text).dataUsingEncoding($.NSUTF8StringEncoding));
}
