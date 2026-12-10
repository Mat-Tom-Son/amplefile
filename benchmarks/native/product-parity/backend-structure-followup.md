# Backend structure follow-up

The lane fast-forwarded to `codex/rust-rebuild` at `a0012dfc`. All source
counts below use that revision as the baseline. There are no Desktop source
changes in this lane after the fast-forward.

## Error signatures

The counts include functions under each crate's `src/`, including inline
tests, whose return type is written as `io::Result<…>` or
`std::io::Result<…>`. Counting both spellings makes the threshold independent
of import style. Thin filesystem helpers and frontend adapters are included.

| Crate | Before | After |
| --- | ---: | ---: |
| Core | 575 | 49 |
| Engine | 567 | 57 |
| Host | 304 | 59 |
| CLI | 32 | 1 |
| Platform | 146 | 19 |
| **Total** | **1,624** | **185** |

Clipboard and Computer Control were touched for hygiene. Their signature
counts stayed at 9 and 55. The total including both is 249. Using the earlier
report’s bare `io::Result` count gives 1,678 → 228 across all seven crates.

Each of the five priority crates owns a typed error result. Domain variants
carry failures and the I/O variant preserves foreign errors and their sources.
The Host renders the CLI's folder-selection and Chat lifecycle errors from
named variants. Core owns Search and folder-selection wording, Engine owns
request errors, and Platform owns app-launch errors. Remaining generic
message-bearing errors and compatibility entry points still carry wording
from individual call sites. Those call sites remain part of the error
consolidation work.

## Records and command payloads

The job journal, output counters, History records, delivery records and job
receipt pin use typed records. Graph summaries, scoped Agent views, person
questions and Host request/status queries use typed projections. Six recorded
job rows exercise the 0.4.1 layout, including the difference between null and
absent fields and native sorted serialization. The fixture excludes the
temporary absolute folder prefix of the recording run.

The following counts cover production string indexing and calls to the old
`string` and `rows` helpers. They include outgoing JSON assembly. They do
not count dynamically indexed fields.

| Source | Before | After |
| --- | ---: | ---: |
| Engine job journal, supervisor and counters | 80 | 0 |
| Engine request graph, delivery and collaboration | 35 | 18 |
| Host conversation and request views | 159 | 85 |

Request results can contain user-supplied JSON. The native records also keep
unknown fields for forward-compatible persistence. Existing external
response envelopes still serialize some replies directly to JSON.

The job receipt pin owns the two established command claim shapes. Core
owns generation rotation for Host receipts, Automation receipts and jobs.
Other receipt payloads still have independent response assembly.

The six entry points called out in the original review stayed split.
Physical source lines for the entry points include the function signature.

| Entry point | Before | After |
| --- | ---: | ---: |
| Host conversation dispatch | 184 | 184 |
| Core standard search | 83 | 83 |
| Engine overview | 45 | 45 |
| Core ranking | 142 | 142 |
| CLI execution | 150 | 150 |
| Host management dispatch | 93 | 102 |

## Lock and hygiene changes

The [lock audit](backend-lock-audit.md) lists the guards by protected
resource. Automation settlement, request lookups, Smart Search shutdown,
File Manager connection updates, and the Pi cache release were audited at
their actual guard boundaries. The shared poison recovery helper also
covers Clipboard and Computer Control and those crates inherit the
workspace lints. Platform safety annotations cover Linux and macOS
implementation sites.

## Qualification

The final formatting, workspace type check and strict backend lint check
passed. The Cargo commands use one job.

```sh
cargo fmt --all
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline -j 1
cargo clippy --locked --offline -j 1 --all-targets -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-cli -p amplefile-platform -p amplefile-computer -p amplefile-clipboard -p amplefile-sync -- -D warnings
```
