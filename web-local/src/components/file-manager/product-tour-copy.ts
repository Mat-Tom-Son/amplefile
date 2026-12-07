import { computerNoun, systemFileManagerName } from "../../lib/platform";

// Edit the words shown in the tour here. Names, commands and diagnostics come
// from the folder and AI app catalogs. Status labels follow shared/model-defaults.
export const firstFolderName = "AmpleFile";
export const tourCopy = {
  opening: { title: "AmpleFile", get body() { return `AmpleFile is a file manager that works with the AI agent apps on this ${computerNoun()}, such as Claude Code and Codex, through the accounts you already have.`; } },
  connectAny: { title: "Connect Any Folder", get body() { return `Connect a folder on this ${computerNoun()} to give it a Worker: an AI agent app that reads, organizes, and changes the files in that folder when you ask. Your files stay where they are and still open in ${systemFileManagerName()}.`; } },
  folders: { title: "Connected Folders", body: "These are the folders where a Worker can work on your files." },
  makeFolder: { title: "Try a Folder", body: `To try it, AmpleFile can make a folder named ${firstFolderName} in Documents. Next, you’ll open it and connect it.`,
    unavailable: "AmpleFile couldn’t open Documents.", failed: "AmpleFile couldn’t make the folder in Documents." },
  openFolder: { title: firstFolderName, body: `Double-click ${firstFolderName} to open it.`, missing: "AmpleFile couldn’t find the folder in Documents." },
  connectFolder: { title: "Connect This Folder", body: "Click Connect This Folder in Info to give this folder a Worker.",
    unavailable: "AmpleFile couldn’t open that folder.", failed: "AmpleFile couldn’t connect this folder." },
  storage: { title: "Connected Folder", get body() { return `Chats are saved in this folder’s hidden .amplefile folder and move with it. AmpleFile keeps model choices and History separately on this ${computerNoun()}.`; } },
  make: "Make the Folder", chooseAnother: "Choose Another Folder…",
  model: { title: "AI Agent Apps", body: "Workers run on these apps. The Worker Model is the model every Worker uses unless its folder has its own.", get empty() { return `No AI agent app is ready to run a Chat on this ${computerNoun()}.`; } },
  message: { title: "Message the Worker", body: "Type a request for this folder or click a suggestion to send it.", empty: "Once an AI agent app is ready, you can ask the Worker to work on this folder’s files here." },
  chats: { title: "Chats", body: "Click a Chat to open it. Working means the Worker is busy, and Question means it needs your answer.", empty: "Your Chats will appear here when you message a Worker." },
  history: { title: "History", body: "Open History to see what changed in this folder and restore a file to an earlier version." },
  browser: { title: "Browser", body: "Click to show or hide the browser below your files." },
  settings: { title: "Settings", body: "Open Settings to change the Worker Model or the way the window looks." },
  start: "Start Tour", skip: "Skip", next: "Next", done: "Done", later: "Set Up Later", replay: "Take the Tour",
  chooseFolder: "Choose a Folder…", newFolder: "New Folder…", workerModel: "Worker Model",
  progress: (step: number, total: number) => `Step ${step} of ${total}`,

  suggestions: {
    folder: ["What’s in here?", "Organize this folder"],
    file: ["Summarize", "Suggest a name"],
    multiple: ["Summarize each", "Put these in a folder"],
  },
  apps: {
    others: "Other AI Agent Apps",
    title: "AI Agent Apps", empty: "No AI agent apps found.",
    checking: "Checking…", check: "Check Again", install: "Install", update: "Update", signIn: "Sign In",
    accounts: { claudeAgent: "Uses a Claude account.", codex: "Uses a ChatGPT account.",
      antigravity: "Uses a Google account.", copilot: "Uses a GitHub account with Copilot.", pi: "Uses your model provider’s API key or sign-in." },
    accountsShort: { claudeAgent: "Claude account", codex: "ChatGPT account", antigravity: "Google account",
      copilot: "GitHub account", pi: "API key or sign-in" },
    codexSignIn: "OpenAI’s sign-in page lists AmpleFile Engine, which connects Codex to your ChatGPT plan.",
    installing: (percent?: number) => percent === undefined ? "Installing…" : `Installing… ${percent}%`,
    signingIn: "Signing in…", cancel: "Cancel", retry: "Try Again", submit: "Submit Code", code: "Code or full URL from the Antigravity sign-in page",
    versionAvailable: (version: string) => `Version ${version} is available.`,
    updating: "Updating…", hide: "Hide", hideUpdate: (name: string) => `Hide ${name} Update`,
    updateApp: (name: string) => `Update ${name}`, updatingApp: (name: string) => `Updating ${name}…`,
    waitingApp: (name: string) => `Waiting to Update ${name}…`, updateFailed: "Update failed.",
    appUpdateFailed: (name: string) => `${name} update failed.`,
    installFailed: "Installation failed.", signInFailed: "Sign-in failed.", terminal: "Continue in Terminal.",
    submitFailed: "The code could not be submitted.", cancelFailed: "Could not cancel setup.",
    copy: "Copy", copied: "Copied", manualCopy: "Select the command and copy it manually.",
    copyCommand: (app: string) => `Copy ${app} Command`,
    showCommand: "Show Command",
  },
};
