import type { FolderSuggestions } from "../../../src/shared/folder-suggestions";
import { fixtureChildLinks, fixtureChildRows } from "./chat-children";
import type { AgentStatus, TreeEntry, ConnectedFolderCheckpoint, ConnectedFolderCustomizationMap, ConnectedFolderFixtureConversation, ConnectedFolderSummary } from "../types";
import { automationTriggerSummary, type FolderAutomationView } from "../../../src/shared/automation-presentation";
import { buildFixtureFileContents, buildFixtureRestorePoints } from "./connected-folder-files";
import type { ConnectedFolderRole } from "../../../src/shared/connected-folder-role";
import { createFixtureBrowserBridge } from "./browser-fixture";
import { buildConnectedFolderRecallFixture, type ConnectedFolderRecallFixture } from "./connected-folder-recall";

export interface ConnectedFolderUiFixture {
  connectedFolders: ConnectedFolderSummary[];
  activeConnectedFolderId: string;
  customizations: ConnectedFolderCustomizationMap;
  trees: Record<string, TreeEntry[]>;
  conversations: Record<string, ConnectedFolderFixtureConversation[]>;
  suggestions?: Record<string, Record<string, FolderSuggestions>>;
  chatActivity?: { unread: string[]; questions: string[] };
  checkpoints: Record<string, ConnectedFolderCheckpoint[]>;
  folderAutomations: Record<string, FolderAutomationView[]>;
  restorePoints: ReturnType<typeof buildFixtureRestorePoints>;
  /** Text a file tab shows, by Connected Folder and path. */
  fileContents: Record<string, Record<string, string>>;
  /** Each Connected Folder's sample Role, by id; a folder without one shows the empty state. */
  roles?: Record<string, ConnectedFolderRole>;
  /** The sample index: ranked hits for Search, each folder's index status, and Related files. */
  recall?: ConnectedFolderRecallFixture;
  agent: AgentStatus;
  /** The Browser pane's sample pages; the preview has no desktop host. */
  browser: NonNullable<NonNullable<Window["ampleFileDesktop"]>["browser"]>;
}

export function buildConnectedFolderFixture(): ConnectedFolderUiFixture {
  const now = "2026-07-10T18:30:00.000Z";
  const snoozedUntil = new Date(Date.now() + 22 * 60 * 60 * 1_000).toISOString();
  // Chat times relative to now, so the Chats list shows a realistic history.
  const ago = (hours: number) => new Date(Date.now() - hours * 60 * 60 * 1_000).toISOString();
  const pastChat = (id: string, title: string, hours: number, ask: string,
    turnModel = { provider: "claudeAgent", model: "claude-sonnet-5-5" }) => ({ id, title, turnModel, createdAt: ago(hours), updatedAt: ago(hours), messages: [{ id: `${id}-u`, role: "user" as const, content: ask, createdAt: ago(hours) }] });
  const home: ConnectedFolderSummary = { id: "fixture-home", name: "Home projects", connectedFolderRoot: "/Users/you/Documents/Home projects", location: { kind: "local", storage: "linked" }, createdAt: now, updatedAt: now };
  // A nested Connected Folder: registered inside Home projects, so it nests under it.
  const bathroom: ConnectedFolderSummary = { id: "fixture-bathroom", name: "Bathroom remodel", connectedFolderRoot: "/Users/you/Documents/Home projects/Bathroom remodel", location: { kind: "local", storage: "linked" }, createdAt: now, updatedAt: now };
  const trip: ConnectedFolderSummary = { id: "fixture-trip", name: "Japan trip", connectedFolderRoot: "/Users/you/Library/CloudStorage/GoogleDrive-you@example.com/My Drive/Japan trip", location: { kind: "local", storage: "linked", providerHint: "google-drive" }, createdAt: now, updatedAt: now };
  return {
    connectedFolders: [home, bathroom, trip], activeConnectedFolderId: home.id,
    folderAutomations: buildFixtureFolderAutomations(),
    suggestions: {
      [home.id]: {
        "": { suggestions: ["Plan my Saturday", "Compare kitchen quotes", "Update the garden checklist"], templateIds: ["weekly-tidy", "organize-new-files"] },
        "Kitchen refresh": { suggestions: ["Check the kitchen budget", "Price the cabinet ideas"], templateIds: [] },
        Garden: { suggestions: ["List what to plant first", "Make a planting checklist"], templateIds: [] },
      },
      [bathroom.id]: { "": { suggestions: ["Compare the tile options", "Check the quote"], templateIds: ["name-new-files"] } },
      [trip.id]: {
        "": { suggestions: ["Check my JR Pass dates", "Find gaps in the itinerary"], templateIds: ["name-new-files", "organize-new-files"] },
        Bookings: { suggestions: ["Find my hotel check-in time"], templateIds: [] },
      },
    },
    customizations: {
      [home.id]: { color: "#0d74ce", color2: "#5c7c2e", iconName: "home", bannerName: "horizon" },
      [trip.id]: { color: "#6550b9", color2: "#c2298a", bannerName: "aurora" },
      [bathroom.id]: { color: "#0f8a8a", color2: "#5c7c2e", iconName: "wrench", bannerName: "horizon" },
    },
    roles: {
      [home.id]: {
        version: 1,
        purpose: "Plans and tracks the home projects: budgets, contractor quotes, and weekend checklists.",
        askFor: ["Where a project stands and what is next", "Which quote is the best fit for a budget"],
        produces: ["Budget summaries", "Weekend checklists"],
        accepts: ["Quotes and invoices", "Photos and measurements"],
        updatedAt: now,
      },
      [bathroom.id]: { version: 1, purpose: "Everything for the bathroom remodel: tile options, quotes, and the contractor schedule.", updatedAt: now },
    },
    recall: buildConnectedFolderRecallFixture({ home: home.id, trip: trip.id, bathroom: bathroom.id }, now),
    agent: { ready: true, configured: true, provider: "claudeAgent", model: "claude-sonnet-5-5", error: null },
    browser: createFixtureBrowserBridge(`${home.id}/fixture-chat-1`),
    trees: {
      [home.id]: [
        { name: "Kitchen refresh", path: "Kitchen refresh", kind: "folder", hasChildren: true, children: [{ name: "ideas.md", path: "Kitchen refresh/ideas.md", kind: "file", sizeBytes: 5240, updatedAt: now }, { name: "budget.xlsx", path: "Kitchen refresh/budget.xlsx", kind: "file", sizeBytes: 48200, updatedAt: now }] },
        { name: "Bathroom remodel", path: "Bathroom remodel", kind: "folder", hasChildren: true, nestedFolder: true, children: [] },
        { name: "Garden", path: "Garden", kind: "folder", hasChildren: true, children: [{ name: "ideas.md", path: "Garden/ideas.md", kind: "file", sizeBytes: 1180, updatedAt: now }, { name: "planting-plan.pdf", path: "Garden/planting-plan.pdf", kind: "file", sizeBytes: 812000, updatedAt: now }] },
        { name: "weekend checklist.md", path: "weekend checklist.md", kind: "file", sizeBytes: 2120, updatedAt: now },
      ],
      [bathroom.id]: [{ name: "tile-options.md", path: "tile-options.md", kind: "file", sizeBytes: 3120, updatedAt: now }, { name: "quote.pdf", path: "quote.pdf", kind: "file", sizeBytes: 154000, updatedAt: now }],
      [trip.id]: [{ name: "Bookings", path: "Bookings", kind: "folder", hasChildren: true, children: [{ name: "hotel.pdf", path: "Bookings/hotel.pdf", kind: "file", sizeBytes: 222000, updatedAt: now }] }, { name: "itinerary.md", path: "itinerary.md", kind: "file", sizeBytes: 8430, updatedAt: now }],
    },
    chatActivity: { unread: [`${home.id}:fixture-chat-1`], questions: [`${bathroom.id}:fixture-tile`, `${home.id}:fixture-weekend-plan`] },
    conversations: {
      [bathroom.id]: [{
        ...pastChat("fixture-tile", "Choose the shower tile", 1, "Compare the two tile quotes.", { provider: "pi", model: "anthropic/claude-sonnet-5.5" }),
        messages: [
          { id: "tile-u", role: "user", content: "Compare the two tile quotes.", createdAt: ago(1) },
          { id: "tile-a", role: "assistant", content: "Both quotes fit the budget. Should I prioritize the slip rating or the shorter delivery time?", createdAt: ago(1) },
        ],
      }],
      [home.id]: [
        { ...pastChat("fixture-weekend-plan", "Plan the weekend work", 0.1, "Make a checklist for the weekend."),
          running: true, streamingAssistant: "", runtimeQuestion: { requestId: "weekend-plan", questions: [
            { id: "day", question: "Which day should I plan for?", options: [{ label: "Saturday" }, { label: "Sunday" }] },
            { id: "projects", question: "Which projects should I include?", multiSelect: true, required: true,
              options: [{ label: "Kitchen" }, { label: "Garden" }, { label: "Bathroom" }] },
          ] } },
        { id: "fixture-chat-1", turnModel: { provider: "claudeAgent", model: "claude-sonnet-5-5" }, children: fixtureChildLinks, title: "Compare contractor estimates", createdAt: ago(0.4), updatedAt: ago(0.4), runtimePreviews: [
          ...fixtureChildRows.map(row => ({ ...row, id: row.child.id })),
          { id: "thinking-1", kind: "thinking", text: "I compared the scope and **checked the allowance assumptions before summarizing the tradeoffs.", phase: "complete", durationMs: 4_200 },
          { id: "tool-1", kind: "tool", toolName: "read", text: "Read finished", detail: "Kitchen refresh/ideas.md", phase: "complete" },
          { id: "thinking-2", kind: "thinking", text: "", phase: "complete", durationMs: 2_600 },
          { id: "tool-2", kind: "tool", toolName: "read", text: "Read finished", detail: "Kitchen refresh/budget.xlsx", phase: "complete" },
          { id: "tool-3", kind: "tool", toolName: "bash", text: "Bash finished", detail: "python3 -c \"import openpyxl; wb = openpyxl.load_workbook('Kitchen refresh/budget.xlsx'); print(sum(c.value or 0 for c in wb.active['C'][1:]))\"", phase: "complete" },
          { id: "tool-4", kind: "tool", toolName: "edit", text: "Edit finished", detail: "/Users/you/Documents/Home projects/Kitchen refresh/ideas.md", phase: "complete" },
          { id: "tool-5", kind: "tool", toolName: "write", text: "Write finished", detail: "weekend checklist.md", phase: "complete" },
          { id: "thinking-3", kind: "thinking", text: "The cabinetry line is the whole difference:\n\n```\nFixed-price quote ....... cabinetry included, no change orders unless the scope itself changes after signing\nAllowance quote ......... cabinetry allowance only, so the final cost moves with the finish choices\n```\n\nI’ll put that in a short table.", phase: "complete", durationMs: 3_900 },
        ], messages: [{ id: "u1", role: "user", content: "Compare the two estimates and make me a short decision table.", createdAt: now }, { id: "a1", role: "assistant", workTrail: fixtureChildRows, content: [
          "I compared the scope, allowances, and timelines. The biggest difference is cabinetry: one quote is fixed-price, while the other leaves it as an allowance.",
          "",
          "### Short decision table",
          "",
          "| Option | Best for | Main risk |",
          "| --- | --- | --- |",
          "| Fixed-price quote | Cost certainty | Less flexibility after signing |",
          "| Allowance quote | More finish choices | Final cost can move |",
          "",
          "> Clarify the cabinetry allowance in writing before choosing.",
          "",
          "- [x] Compare scope",
          "- [ ] Confirm cabinetry amount",
          "- [ ] Check the timeline against [weekend checklist.md](<weekend checklist.md>)",
          "",
          "```text",
          "Decision: wait for the cabinetry clarification, then choose the fixed-price quote if scope is equivalent.",
          "```",
        ].join("\n"), createdAt: now }] },
        { id: "fixture-chat-2", turnModel: { provider: "copilot", model: "gpt-5.5" }, title: "Plan this weekend", createdAt: now, updatedAt: "2026-07-09T16:00:00.000Z", archivedAt: null, snoozedUntil, messages: [
          { id: "u2", role: "user", content: "Turn my checklist into a realistic Saturday plan.", createdAt: now },
          { id: "c2", role: "system", kind: "context_compaction", content: "Conversation context compacted. Earlier messages were summarized to make room; your chat history is still available.", createdAt: now },
          { id: "a2", role: "assistant", content: "Saturday fits if the hardware store comes first and the garden waits until after lunch. I moved the contractor call to 4:00 so it lands after the measurements, and left Sunday afternoon open.", createdAt: now },
        ] },
        pastChat("fixture-chat-4", "Draft a reply to the contractor", 3, "Draft a short reply asking for the cabinetry allowance in writing.", { provider: "copilot", model: "gpt-5.5" }),
        pastChat("fixture-chat-5", "Find a dishwasher under $900", 26, "Find three quiet dishwashers under $900 that fit a 24-inch opening.", { provider: "codex", model: "gpt-6.2-astra" }),
        pastChat("fixture-chat-6", "Summarize the garden plan", 24 * 3, "Summarize planting-plan.pdf into a one-page checklist."),
        pastChat("fixture-chat-7", "Paint color shortlist", 24 * 9, "Pick three warm whites that work with sage cabinets."),
        pastChat("fixture-chat-8", "Insurance renewal questions", 24 * 36, "What should I ask before renewing the home insurance?"),
        pastChat("fixture-chat-9", "Organize receipts by month", 24 * 95, "Sort the receipts folder into one folder per month."),
      ],
      [trip.id]: [
        { ...pastChat("fixture-chat-trip-1", "Compare JR Pass options", 0.1, "Is a 7-day JR Pass worth it for this itinerary?", { provider: "antigravity", model: "gemini-pro" }), running: true, streamingAssistant: "I’m comparing the fares for each leg of your itinerary." },
        pastChat("fixture-chat-trip-2", "Restaurant list for Kyoto", 24 * 12, "Make a short list of quiet dinner spots near the ryokan."),
        { id: "fixture-chat-3", title: "Build a relaxed itinerary", createdAt: now, updatedAt: now, archivedAt: "2026-07-11T12:00:00.000Z", snoozedUntil: null, messages: [{ id: "u3", role: "user", content: "Use the bookings and make a relaxed seven-day itinerary.", createdAt: now }] },
      ],
    },
    restorePoints: buildFixtureRestorePoints(),
    fileContents: buildFixtureFileContents(home.id, trip.id),
    checkpoints: {
      [home.id]: [{ checkpointId: "cp-home-1", createdAt: now, label: "Before reorganizing project notes", reason: "before_turn", fileCount: 5 }],
      [trip.id]: [{ checkpointId: "cp-trip-1", createdAt: now, label: "Before itinerary edits", reason: "before_turn", fileCount: 2 }],
    },
  };
}

/**
 * Sample automations for the preview's Connected Folder–owned Automations tab, keyed
 * by Connected Folder. One automation touches both Connected Folders — it watches Home projects and
 * copies to Japan trip — so each Connected Folder shows its own side of it; the other
 * starts a Chat in Home projects every 30 minutes and is off.
 */
function buildFixtureFolderAutomations(): Record<string, FolderAutomationView[]> {
  const kitchenToTrip = {
    automationId: "fixture-kitchen-to-trip",
    title: "Send kitchen ideas to the trip folder",
    state: "on" as const,
    triggerSummary: automationTriggerSummary({
      kind: "files-changed",
      connectedFolderId: "fixture-home",
      watch: { kind: "tree", path: "Kitchen refresh", recursive: true, extensions: [".md"] },
      debounceSeconds: 10,
      cooldownMinutes: 30,
    }),
    nextRunAt: null,
    lastRun: { at: "2026-11-03T17:45:00.000Z", outcome: "succeeded" as const },
  };
  return {
    "fixture-home": [
      { ...kitchenToTrip, roles: ["watches", "copies-from"] },
      {
        automationId: "fixture-budget-check-in",
        title: "Budget check-in",
        state: "off",
        triggerSummary: automationTriggerSummary({ kind: "interval", intervalMinutes: 30 }),
        nextRunAt: null,
        lastRun: null,
        roles: ["chats-here"],
      },
    ],
    "fixture-trip": [{ ...kitchenToTrip, roles: ["copies-to"] }],
  };
}
