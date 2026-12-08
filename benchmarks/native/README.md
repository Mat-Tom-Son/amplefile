# AmpleFile rewrite benchmarks

The [scorecard](scorecard.json) defines the proposed outcomes and performance targets for native GPUI and the Rust Engine. The production reference builds are macOS 0.4.0 and Linux 0.4.1. The kit includes a CLI timing probe, a released-command inventory, and a [paired Linux window pilot](window/README.md). The [qualification ledger](status.json) links measured workloads and tracks formal gates on each platform.

## Reproduce the Linux pilot

The [paired Fedora comparison](comparison/linux-native-d9fc6814aae5/README.md) covers startup, settled process-family memory, scrolling in 10,000 files, and Worker replies on the build with inline onboarding and release-managed Codex discovery. It records controlled Worker turns and live Codex replies with raw samples and executable hashes.

On a Linux system with the installed AmpleFile RPM, Rust, coreutils, Xvfb, and a session D-Bus, run from this directory. Use a new receipt filename on every run.

```sh
cargo build --release --locked
env -u WAYLAND_DISPLAY XDG_SESSION_TYPE=x11 xvfb-run -a dbus-run-session -- \
  target/release/amplefile-benchmark \
  /opt/AmpleFile/bin/amplefile /opt/AmpleFile/amplefile-desktop \
  linux-0.4.1-1 another-linux-baseline.json
```

The driver runs two warmups and 20 timed invocations, each from its own empty profile. It validates the working directory and every field in the published JSON response. It retains raw times and failures, hashes the executables, packaged application payload when present, and runner source, and records the host environment. A failed response invalidates the batch. A receipt that is missing, incomplete, or belongs to different build inputs cannot support a pass. The time covers one CLI read. It excludes desktop window readiness, frame delivery, and model work. The pilot's sample size supports a descriptive median; do not use its extremes to claim tail improvements. The run targets the configured temporary filesystem; use the same one for paired runs.

## Freeze the workloads before assigning implementation

Generate each folder from a recorded seed. Keep path, kind, content digest, relevant timestamps and supported metadata in a manifest. Include a short everyday task and a stress task, known search answers, scripted harness events and a seeded previous-release profile. Version and hash the generator, fixture, independent checker and platform driver. Run each on its tagged reference build. Archive failures as well as passes. Mark a known baseline defect explicitly and provide a separate corrected expectation if the product decision changes.

A result belongs to one scenario version, OS and machine. Maintain separate fields for baseline evidence, candidate correctness, candidate timing and decision. Suggested decision values are pending, failed, parity verified, faster verified, regression, and inconclusive. Report counts by required scenario and OS; the denominator is fixed for each milestone. Retired Browser behavior has its own record and contributes no speed credit. Tests tied to React markup or Electron internals can inform the portable checks; passing a different count of framework tests cannot establish parity.

## Compare release builds

Use the same physical machine, power profile, filesystem, display size/scale/refresh rate, provider readiness and fixture on each side. Reclone the same *starting* profile before each trial. Run on Apple silicon and on target Linux hardware. Virtual X11 is suitable for the command pilot or functional checks; qualify frame delivery on real Mac and Linux displays. Separate first-ever profile setup, process-cold with warm OS cache, post-reboot cold, and hot interactions. Record the exact cache treatment. Time visible readiness, data completeness and Engine readiness separately so shifting work past first paint shows up.

For a release claim, compare same-machine paired baseline/candidate blocks in seeded randomized order, with balancing and cooldown. Keep machines free of competing builds and agent runs. Before comparison run the unchanged reference against itself and estimate measurement noise. Begin with 30 independent pairs per machine for launch and footprint. For interaction tails begin with 100 input events per session over 30 paired sessions. Resample paired sessions, not adjacent frames or keystrokes; compute confidence bounds on the declared statistic. Freeze sample sizes before running the candidate; use a fresh comparison if a pilot shows more pairs are needed. Keep all failures. Do not rerun until a favorable result appears.

Use an external monotonic observer. On Linux measure proportional set size with smaps_rollup for every owned process; on Mac use physical footprint and retain process-level breakdowns. Compare each OS only to its own baseline. Count helpers that exit before steady state in the peak and CPU results. Track packaged download and installed bytes separately, including models and the embedded runtime. Document features present and dependency ownership with each comparison.

## Assign work to agents

A measurement owner writes the observable journey and checker first; implementation agents can run them locally. An independent verifier builds the exact integrated commit and checks it against the frozen versions. Keep a second seed or document set for the verifier. Store the command, run IDs, reference and candidate commits, artifact digests, tool versions, environment, every raw observation, outcome and trace in each result. Keep noisy developer timings as diagnostics and serialize qualification on the reference machines. A changed checker or target starts a new scenario revision and requires both builds to run again.

Track work in small milestones. First qualify opening a real folder, navigating it and opening an existing Chat. Next qualify one real harness, durable replies, Stop and restart, then a second harness under the same contract. Follow with file recovery, search, Automations, upgrade compatibility and packaging. Record unsupported actions as pending and count only those scenarios both builds completed correctly toward a speed claim.

The release already offers a Linux installed-product smoke using a deterministic local model peer. It checks a Worker action through the installed CLI, exact output bytes, Folder identity, Chat, History and a request record. Its Linux-specific sandbox check and external Pi adapter describe the baseline. Carry the product outcomes over to Rust and run a separate versioned compatibility lane for each supported agent. Use the current search relevance set and file-move/recovery cases as additional fixture sources.

## First assignment and handoff

Before broad implementation, have the measurement team implement UI-01, UI-02, RES-01 and the replayable Engine scenarios against the tagged app. An implementation agent can work on a scenario as soon as its reference evidence and checker are frozen. A parity milestone can pass while a speed decision is pending. One failure in data integrity, interruption, or recovery prevents graduating the affected milestone. Freeze the expected scenarios for each milestone before dividing work among agents.

Each verification handoff should fit in one row.

| Scenario and OS | Reference → candidate build | Correctness evidence | Baseline → candidate metric | Confidence interval | Decision |
|---|---|---|---|---|---|
| UI-01, Linux | Exact package hashes | Recording of selection and independent file manifest | Median milliseconds to usable selection | Candidate/reference | Pending until measured |

A Linux release smoke run may need the Electron process to be the direct child of the test driver. In a virtual X11 session, point the driver at a temporary launcher that executes the installed binary with `--ozone-platform=x11`. Without the flag, the packaged app can relaunch itself under X11 and the driver interprets its original process exiting as a startup failure. This affected the initial virtual-display run. Use the published smoke script on a fresh private profile and keep its seed and verify phases separate. This is supporting Linux behavior evidence; it does not qualify performance on Wayland or macOS.

The [status snapshot](status.json) links the reference evidence available on December 7. The [negative control](negative-control.json) used a command that exited successfully but returned an incorrect working directory. The grader rejected every attempt and withheld the timing summary.
