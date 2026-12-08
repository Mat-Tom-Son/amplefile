# Worker and Automation qualification on Linux

The [Engine round 4 parity report](engine4.md) covers Worker tools, Computer
Control, Copilot's instruction transcript, and the Claude Code update flow.

The [keyboard-to-visible-reply comparison](reply-visible/README.md) covers 32 controlled Worker turns and four live Codex turns on the installed release and the frozen Rust desktop.

These scenarios use two real desktop programs, the installed AmpleFile 0.4.1 CLI and its Rust counterpart, and a release-installed Pi executable. A private OpenAI-compatible loopback peer supplies known model events without a provider account. Pi executes its own file tool and sends the result back to the peer. The released and native apps each use an independently seeded profile and an ordinary Connected Folder with a portable Chat.

## Worker latency

The first measured series had one newly launched desktop process session per implementation. Each session produced one first turn and five subsequent turns in the same Chat. The medians below use those five subsequent turns. Both products used the same 80 ms peer delay for each model round and an additional 480 ms between the first word and the final chunk. X11 captured the live right pane on a 12 ms target cadence plus image transfer and processing. Tesseract located the unique first word in the final image after settlement. The checker searched the earlier image sequence for the matching glyphs. The portable-log observer timestamped the first matching record it read.

| Warm turn boundary | Released 0.4.1 | Native Rust |
| --- | ---: | ---: |
| Installed CLI send to first model request | 658 ms | 559 ms |
| First model text emitted to visible first word | 613 ms | 142 ms |
| Final model event to saved portable reply | 127 ms | 98 ms |
| Controlled time inside the model peer across both calls | 641 ms | 641 ms |

In the same series, Stop acknowledged in 335 ms on the release and 16 ms on Rust. Successful deletion of the disposable test file was observed 1,772 ms and 533 ms after Stop respectively. Deletion conflicted while the Worker was running, the task settled as aborted, and the CLI wait exited 5 on both products. The deletion interval includes the separate wait, status and deletion CLI calls.

Sampled CPU across the six-turn desktop process family and external harness fell from 22.52 to 12.83 CPU-seconds. The short post-open idle sample regressed from 50 ms CPU over 1.72 seconds to 260 ms over 1.75 seconds. Active CPU sampling covered 26.09 and 16.31 seconds respectively, including the observer's post-turn delay. The sampler excludes the external measurement program and the fresh CLI process it launches. It counts tagged process-tree user and system ticks approximately every 100 ms. A process that exits entirely between samples can be missed. The ten-minute [indexed-idle scenario](../idle/) measures sustained idle. The Engine series measures the Linux software-rendered desktop, a controlled model peer and one filesystem. It supplies no wall-clock inference metric for cloud providers or timing evidence for macOS. [Released raw observations](linux-release-engine.json) · [Native raw observations](linux-rust-engine.json)

A second independently seeded process session used one first turn and 15 subsequent turns per product. Each of the 16 turns added an installed CLI readback check for exactly one prompt and exact final answer. Warm median send to first model request was 994 ms on the release and 552 ms on Rust. First model text to first visible word was 696 ms and 188 ms. Final model event to the portable reply was 217 ms and 93 ms. The short post-open sample used 50 ms CPU over 1.74 seconds on the release and 1,070 ms over 1.78 seconds on Rust. The native desktop process accumulated all the ticks in both short idle samples. These observations include initial display work after opening the Chat. [Released 16-turn repeat](linux-release-engine-repeat.json) · [Rust 16-turn repeat](linux-rust-engine-repeat.json)

A third launch per product included a Rust observer at the actual Pi RPC pipes. It forwarded the vendor's original executable, arguments and JSON bytes under the disposable managed prefix. The wrapper timestamped inbound prompt bytes and outbound first text and terminal events, then restored the original vendor launcher. The five warm medians below distinguish the product's submitted command, the vendor's model request and the product's visible or durable outcome. [Released Pi RPC observations](linux-release-pi-wire.json) · [Native Pi RPC observations](linux-rust-pi-wire.json)

| Warm Pi RPC boundary | Released 0.4.1 | Native Rust |
| --- | ---: | ---: |
| CLI send to prompt bytes at Pi's input pipe | 594 ms | 57 ms |
| Prompt bytes to first request at the model peer | 29 ms | 436 ms |
| First model text to Pi's first text delta | 0.7 ms | 1.4 ms |
| Pi's first text delta to first matching pixels | 600 ms | 136 ms |
| Pi's final event to saved portable reply | 115 ms | 103 ms |

Rust starts a vendor process for each turn. Queuing a prompt to that process and the executable consuming the prompt are distinct observations. The slower input-pipe-to-model interval includes vendor initialization. The total depends on the release, the harness and the machine.

The fourth launch reversed product order and recorded Pi's explicit `agent_start` response. This brought the four latency series to **34 real turns per product, including 30 warm turns**. These are four independent application launches on one machine. Repeated turns within one launch share a process, filesystem caches and Chat history. The scorecard’s independent-launch confidence threshold stays open.

| Warm boundary using the explicit vendor event | Released 0.4.1 | Native Rust |
| --- | ---: | ---: |
| Installed CLI send to Pi’s emitted `agent_start` | 510 ms | 349 ms |
| Submitted prompt bytes to Pi’s `agent_start` | 7 ms | 316 ms |
| Pi’s `agent_start` to first model request | 13 ms | 36 ms |
| Pi’s first text delta to first matching pixels | 588 ms | 206 ms |
| Pi’s `agent_end` to saved portable answer | 96 ms | 93 ms |

The checker saved the actual sampled ink around the matching glyphs. Each image contains the preceding sample on the left and the first matching sample on the right, at the same coordinates. [Released first paint](linux-release-first-paint.png) · [Native first paint](linux-rust-first-paint.png) · [Released admission samples](linux-release-pi-admission.json) · [Native admission samples](linux-rust-pi-admission.json)

## Admission, interruption and restart

The [desktop crash regression](lifetime/README.md) covers Engine retirement, reattachment, background jobs and Automation scheduling after a desktop process dies.

The checker dropped the CLI's output channel, read its caller-known request ID in the durable journal, and killed the sending CLI while it was still running. It tried the same request again. Both products refused the replay, returned the original receipt and produced exactly one user row and one model turn. While the model stream was open, the desktop navigated to an independently verified Home folder. The last window then accepted a real X11 close-window event. The Worker finished in the background, and the installed CLI read the exact assistant suffix.

The checker also killed the external Pi process while its model socket was open. It identified that process by the TCP connection to the private peer, the unique socket inode and membership in the tagged desktop process family. The release observed failure after 633 ms and Rust after 293 ms. Both returned an unsuccessful wait, persisted the failure through restart and made no replacement model call. A second restart preserved a waiting question. Answering it twice produced one successful continuation with the exact expected file and a rejected second answer. Each recovery scenario used one profile and three launches. [Released recovery](linux-release-recovery.json) · [Native recovery](linux-rust-recovery.json)

## Automations

The products watch one private tree using a one-second debounce. Three arriving files must produce one run, and one external arrival during that run must produce one follow-up. The real Pi Worker wrote a file during both runs. The next run's cause named only the external arrival. An additional external file arriving inside the follow-up produced no third run through a seven-second observation window. A new independent write then started a third run. The test stopped it while the model stream was open, introduced another file, restarted the app and verified seven more seconds with exactly three run IDs. The raw records contain each run cause, the hop receipts, the successful file contents check, the stop interval and tagged CPU. The first three arrivals took 2,617 ms to reach admission on release and 3,019 ms on optimized Rust. Stop to observed drain took 380 ms and 238 ms. Each implementation supplied one sample for each transition, so folder polling and debounce make the absolute detection times phase-dependent. The first native diagnostic run used a development build and separately passed the same checks. [Released Automation run](linux-release-automations.json) · [Optimized Rust Automation run](linux-rust-automations.json) · [Native diagnostic run](linux-rust-automations-pilot.json)

## Reproduce

Use Linux x86-64, Xvfb with XTest, D-Bus, software Vulkan, 32-bit X11 pixels and an installed English Tesseract 5.5 shared library. Use the release's supported Node toolchain only for its fixture seeder. Build the native programs using the [native development instructions](../../../docs/native-rust.md). Keep the three native executables together and frozen during collection.

From the repository root, set the release source and native binary directory and create two new disposable profiles. These are absolute registration identities. Never copy a seeded profile to another path.

```sh
release_source=/absolute/path/to/linux-0.4.1-source
native_bin=/absolute/path/to/frozen-native-binaries
bench_dir="$PWD/out/native/worker-scorecard"
mkdir -p "$bench_dir"

export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json
export XDG_SESSION_TYPE=x11
unset WAYLAND_DISPLAY
for variant in release native
do
  xvfb-run -a -s '-screen 0 1440x900x24' dbus-run-session -- \
    node "$release_source/scripts/linux-installed-smoke.mjs" --phase seed \
    --profile-root "$bench_dir/$variant" \
    /opt/AmpleFile/amplefile-desktop /opt/AmpleFile/bin/amplefile
done

CARGO_TARGET_DIR="$PWD/target/native-probes" cargo build --release --locked \
  --manifest-path benchmarks/native/window/Cargo.toml --bin profile_journey
runner="$PWD/target/native-probes/release/profile_journey"
for mode in engine recovery auto
do
  xvfb-run -a -s '-noreset -screen 0 1440x900x24' dbus-run-session -- \
    "$runner" "release-$mode" /opt/AmpleFile/amplefile-desktop /opt/AmpleFile/bin/amplefile \
    "$bench_dir/release" "$bench_dir/release-$mode.json"
  xvfb-run -a -s '-noreset -screen 0 1440x900x24' dbus-run-session -- \
    "$runner" "native-$mode" "$native_bin/amplefile-desktop" "$native_bin/amplefile" \
    "$bench_dir/native" "$bench_dir/native-$mode.json"
done
```

Each run refuses to overwrite its receipt. Both the seed marker and the loopback-only synthetic provider settings must be present. The peer restores its temporary model endpoint on exit. A new Engine series uses reply words absent from the portable log. Fresh seeds also reset Chat length and the first-use tour. Set `AMPLEFILE_BENCH_TURNS` to 2–30 for the number of consecutive turns per application launch. Set `AMPLEFILE_BENCH_PI_WIRE=1` for the extra RPC observer and `AMPLEFILE_BENCH_PIXELS=1` to export the adjacent sampled ink crops around the first successful match. The raw evidence records binary hashes, every model emission and actual screen, file, CLI and portable-log observations. Vendor-specific protocol results include Claude Code, Codex, GitHub Copilot and Antigravity in isolated environments. Current Antigravity evidence reaches the vendor handshake and sign-in boundary. [Real vendor results](../linux-rust-harness-protocols.json)

## Retaining a Pi process between turns

The Rust Engine launches an external Pi per turn and resumes the saved Chat. Under a private network and PID namespace, five subsequent prompts on one already-running Pi 1.8.0 reached the vendor's `agent_start` in a median 7.7 ms. The resident vendor alone occupied 138.9 MiB PSS. This probe ran below the AmpleFile host.

The test then changed the Worker system instructions and the selected model's loopback endpoint, keeping the same working directory and Chat. The resident process submitted the next model request to the **previous endpoint with the previous instructions**. Starting a fresh process on the same session file used the updated endpoint and instructions; the peer still saw the first user message in the existing Chat. Every turn executed Pi’s real file write. This is the reason the Engine retains per-turn process ownership. A future reusable adapter would need to verify a fresh vendor resource and authorization context before releasing any input to an idle process. The vendor launcher already calls Node’s `enableCompileCache()`. A separate alternating test records ordinary cold launches and cold launches with an explicitly selected cache directory. [Raw reuse and launch-cache observations](linux-pi-reuse.json)

On the same Fedora setup, build the runner as above, then use the private loopback namespace below. The released fixture is mounted read-only; the probe uses temporary credentials and model configuration. Choose an empty output directory.

```sh
mkdir -p "$bench_dir/pi-reuse"
bwrap --unshare-user --unshare-net --unshare-ipc --unshare-pid --die-with-parent \
  --clearenv --setenv HOME /empty-home --setenv PATH /usr/bin \
  --setenv AMPLEFILE_BENCH_PRIVATE_NET 1 \
  --ro-bind /usr /usr --symlink usr/lib /lib --symlink usr/lib64 /lib64 --symlink usr/bin /bin \
  --proc /proc --dev /dev --tmpfs /tmp --dir /empty-home \
  --ro-bind "$runner" /runner --ro-bind "$bench_dir/native" /profile \
  --bind "$bench_dir/pi-reuse" /evidence \
  /runner pi-reuse /usr/bin/true /usr/bin/true /profile /evidence/reuse.json
```

## Signed-in Workers on Fedora

The resident Rust host independently selected, launched and recorded a real Antigravity Worker and a real Codex Worker in disposable Connected Folders. Each returned the requested sentence using the chosen Chat model. The probe read the resulting portable assistant message, the saved Chat choice and the harness id in the durable turn. Antigravity returned eight models from the released installation and used Gemini 4 Neon. Codex returned eight models and used GPT-6.2-Sol. Both runs used the person's existing vendor login in a temporary home. The recorded durations each describe a single request. [Signed-in Worker evidence](linux-signed-in-workers.json)

Claude Code 2.1.337 initially reported a signed-in account and four distinct models. Its first Worker failed with the vendor's explicit OAuth refresh rejection. A fresh-profile run of the corrected host allowed the vendor's one-shot status command to exit, rechecked status after model initialization, and reported **Sign In Needed** with zero available models before sending a prompt. A grant may still be rejected by the provider after discovery. The Rust host remembers an explicit terminal OAuth rejection for that grant and recognizes a changed login on the next discovery. The machine-local rejection marker contains a digest of the vendor-reported login identity and expiry. The native Settings window displayed **Sign In Needed** and a **Sign In** button in the isolated Claude profile. [Captured Settings window](linux-claude-sign-in-needed.png) Pi and the standalone GitHub Copilot CLI were absent in this desktop environment. [Observed results](linux-signed-in-workers.json) · [Claude Code credential management](https://code.claude.com/docs/en/authentication#credential-management)

The original Codex reply used the Codex executable on the development shell’s PATH, ChatGPT’s bundled 0.173.0-alpha.4.1. On this machine Niri starts the native desktop with a shorter PATH. The released app has a complete, separate Codex CLI 0.174.0 under its managed installation. With that executable and the regular Codex CLI login, native Settings reported **Ready** and displayed eight models. With the same executable and an empty account store, the host reported **Sign In Needed**. The desktop discovery check sends no model prompts. [Niri discovery results](linux-niri-codex.json) · [Corrected native Settings](linux-niri-codex-after.png) · [Fresh onboarding](linux-niri-codex-tour.png)

The opt-in probe requires Fedora x86-64, Bubblewrap and the release installation. Its final two arguments are the directory containing the three native binaries and the current release profile. Use the release profile which owns the managed Antigravity installation. The default Rust profile is resolved inside the temporary home. Model discovery sends no prompt. Each invocation of `reply` submits one real vendor request using the selected account's allowance. The `timeout` case uses a local silent process and takes about 75 seconds. [Qualification runner](qualify-signed-in-worker.sh)

```sh
cargo build --locked -p amplefile-cli -p amplefile-host --bins --example signed_in_worker
benchmarks/native/engine/qualify-signed-in-worker.sh catalog claudeAgent target/debug "$HOME/.config/AmpleFile"
benchmarks/native/engine/qualify-signed-in-worker.sh catalog codex target/debug "$HOME/.config/AmpleFile"
benchmarks/native/engine/qualify-signed-in-worker.sh signedout codex target/debug "$HOME/.config/AmpleFile"
benchmarks/native/engine/qualify-signed-in-worker.sh reply antigravity target/debug "$HOME/.config/AmpleFile"
benchmarks/native/engine/qualify-signed-in-worker.sh reply codex target/debug "$HOME/.config/AmpleFile"
benchmarks/native/engine/qualify-signed-in-worker.sh timeout claudeAgent target/debug "$HOME/.config/AmpleFile"
cargo test --locked -p amplefile-engine
```
