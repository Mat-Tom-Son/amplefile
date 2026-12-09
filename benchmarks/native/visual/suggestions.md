# Generated suggestions on return to Info

The desktop keeps the last completed request and Automation suggestions for
each Connected Folder and relative path in the current application session.
On return to Info it uses the saved answer in the first render and asks the
Engine to refresh it immediately in the background. A cold read still waits
600 ms. A model-settings change clears the desktop cache.

## Baseline

In the recorded baseline, Rust painted the generic controls whenever Info
became eligible again. Leaving Info or selecting a file dropped the active
read and its answer. The next read started empty, waited 600 ms, and installed
the answer only while it still owned that view. The
request buttons fall back to “What’s in here?” and “Organize this folder.”
The Automation section shows all unenabled templates until it receives
selected IDs, while keeping existing Automations visible.
[Current desktop cache and refresh](../../../crates/amplefile-desktop/src/folder_suggestions.rs)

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

The driver waits for both generated controls, visits History and samples
AT-SPI after returning to Info. It requires both on the first Info sample
and fails if any generic control appears. The Rust journey also changes a
fixture file and checks that the cached controls stay visible until the
new request and Automation arrive. The elapsed figures in the baseline include
X11 input dispatch and AT-SPI enumeration. They measure time to an observed
sample. The source accounts for the delay independently of sampling time.
[Baseline](report.md#suggestion-cache-on-return-to-info)
