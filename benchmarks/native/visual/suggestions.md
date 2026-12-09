# Generated suggestions on return to Info

Rust paints the generic request buttons and Automation suggestions every time
Info becomes eligible again. The behavior follows from the lifetime of the
window's read. Render calls `sync_folder_suggestions`. Leaving Info or
selecting a file makes the read ineligible and drops it. Returning creates a
new read with an empty answer. The desktop waits 600 ms before calling the
host, then installs the answer only if the read still owns that view. The
request buttons fall back to “What’s in here?” and “Organize this folder.”
The Automation section shows all unenabled templates until it receives
selected IDs, while keeping existing Automations visible.
[Render call](../../../crates/amplefile-desktop/src/views.rs#L658) ·
[Eligibility and drop](../../../crates/amplefile-desktop/src/folder_suggestions.rs#L29-L47) ·
[Debounce and update](../../../crates/amplefile-desktop/src/folder_suggestions.rs#L60-L92) ·
[Requests and Automations](../../../crates/amplefile-desktop/src/folder_suggestions.rs#L97-L134)

The Rust host's generated-answer cache lives in memory for the Engine
session and holds up to 64 fingerprints. Even a hit follows model/catalog
resolution, a background folder-context scan and prompt hashing. The first
host reply is `Pending`, and the desktop's client polls at 150 ms
intervals. With a matching fingerprint and no contention, this path has
the 600 ms window delay plus at least one 150 ms polling interval.
A changed fingerprint can start a fresh model call. An Engine restart loses
the cache. [Read admission and cache](../../../crates/amplefile-host/src/suggestions.rs#L153-L205) ·
[Pending response](../../../crates/amplefile-host/src/suggestions.rs#L100-L130) ·
[Client polling](../../../crates/amplefile-host/src/suggestions.rs#L219-L239)

0.4.1 also waits 600 ms on a cold read. Its renderer keeps a completed
answer in the module-scoped `written` map, keyed by the Connected Folder,
relative path and model revision. On return to Info the hook reads that
map during render and skips the scheduled fetch on a hit. It uses the
same answer for both the request and Automation suggestions. Its separate
in-memory host cache keeps settled work by folder, path and model, letting
a fresh renderer fetch that answer if its own map is empty.
[0.4.1 renderer cache](https://github.com/Mat-Tom-Son/amplefile/blob/a11465b3e98bf2ec4524cfdc59b821277d305e9b/web-local/src/components/file-manager/useFolderSuggestions.ts#L5-L24) ·
[0.4.1 Info wiring](https://github.com/Mat-Tom-Son/amplefile/blob/a11465b3e98bf2ec4524cfdc59b821277d305e9b/web-local/src/components/file-manager/FileManagerPanel.tsx#L108-L138) ·
[0.4.1 host cache](https://github.com/Mat-Tom-Son/amplefile/blob/a11465b3e98bf2ec4524cfdc59b821277d305e9b/src/local/api/folder-suggestions.ts#L100-L148)

The driver waits for the generated result, visits History and samples
AT-SPI after returning to Info. The elapsed figures in the baseline include
X11 input dispatch and AT-SPI enumeration. They measure time to an observed
sample. The source accounts for the delay independently of sampling time.
[Baseline](report.md#suggestion-cache-on-return-to-info)
