# Worker keyboard input to visible reply

On Fedora, the installed Linux 0.4.1-1 release and the frozen Rust desktop at `d9fc6814aae5` completed all 32 controlled Worker turns. The first turn in each of four independently launched sessions reached visible reply text a median 667 ms sooner on Rust. The 12 subsequent turns per product reached it 203 ms sooner at the median. All four paired session medians favored Rust.

| Time to first visible reply | Released median | Rust median | Released range | Rust range |
| --- | ---: | ---: | ---: | ---: |
| Return, first turn after launch | 1,466 ms | 799 ms | 1,435–1,509 ms | 796–829 ms |
| Return, subsequent turns | 1,000 ms | 797 ms | 961–1,024 ms | 786–1,036 ms |
| Controlled first model text, subsequent turns | 558 ms | 118 ms | 545–587 ms | 91–214 ms |

The subsequent-turn p90 was 1,018 ms on the release and 813 ms on Rust. A single Rust observation reached 1,036 ms. The median span between the preceding capture and the first matching frame was 10.5 ms on the release and 11.4 ms on Rust. These are measurements on one software-rendered Fedora desktop and four session pairs. [Summaries with quartiles, p90 and per-pair medians](controlled-summary.json) · [All individual samples](controlled-samples.json) · [Order, machine and program hashes](controlled-plan.json) · [Every before-and-after pixel crop](pixel-crops.tar.gz) · [Release example](release-reply.png) · [Rust example](native-reply.png)

The separate live Codex check ran two harmless prompts in reversed product order. Each settled Worker record reported Codex, `gpt-6.2-sol` and six output tokens. Both products returned the same exact answer in each pair. For **Silver**, Return to visible reply was 2.795 s on the release and 3.594 s on Rust. For **Copper**, it was 3.436 s on the release and 2.533 s on Rust. Each implementation was faster once. These four requests include the live provider's network and service time. [Exact prompts, model readback, executable hashes, frame brackets and individual timings](live-codex.json)

## Measurement method

The primary measurement begins immediately before XTest delivers Return in a focused Worker composer. The observer reads the real X11 window until the first frame containing the answer’s unique first word. It locates the glyphs in the settled answer with OCR, then matches their foreground silhouette across the entire captured transcript in each earlier frame. Before-and-after pixel crops show what was visible at the same location in adjacent samples. Each raw trial records the last nonmatching capture start and first matching capture end.

The controlled experiment uses the same release-installed Pi package from the same disposable seed. Its private model endpoint asks the actual harness to write a file, waits for the tool response, emits a distinct word, then emits the remainder of the answer. The ordinary CLI independently reads back one exact prompt and one exact answer. The observer verifies the actual file bytes. Absolute times for X11, the loopback model and the Pi wire tap use one monotonic timebase. Sampling sleeps for 8 ms between captures and includes the time to read pixels and the portable transcript.

Each process session starts from a restored copy of one completed release seed at the original absolute path. Four session pairs alternate release–Rust and Rust–release. Every launch records its first turn separately from three subsequent turns, for 32 total turns. The X server runs privately in software at 1440 × 900. Both product windows are sized to 1280 × 800. OS filesystem caches remain warm across launches. These probes measure the virtual display rather than the physical monitor’s scan-out.

## Reproducing the controlled experiment

Seed one disposable absolute profile using the released Linux smoke seeder, following the [Engine benchmark instructions](../README.md). Stop the seed process. Preserve an untouched copy of its completed profile, including the folder, using `cp -a --reflink=auto`. Keep the seeded absolute path for the active restore. The driver renames that active directory before restoring each session and refuses to use a profile without the expected fixture marker. Use this routine only with the disposable fixture created for this benchmark.

```sh
cargo build --release --locked --manifest-path benchmarks/native/window/Cargo.toml --bin profile_journey
python3 benchmarks/native/engine/reply-visible/paired.py \
  "$PWD/benchmarks/native/window/target/release/profile_journey" \
  "$trial/active" "$trial/baseline" "$frozen_native_bin" "$evidence_root/worker-visible"
```

The output contains the predetermined order, binary and model hashes, individual input and observation times, adjacent pixel crops, per-session load averages and paired medians. The summary keeps first turns and subsequent turns separate and gives minimum, quartiles, median, p90 and maximum. Scored sessions require each observed answer to follow its real model event.

## Live Codex check

The optional live check uses `live-codex.sh` with the same frozen executable triplet and a temporary, private release-seeded profile. It uses the installed Codex executable, the machine’s currently signed-in account and a RAM-only copy of the vendor login. The Codex process runs in a private mount and PID namespace. The disposable desktop runs on the same X11 setup as the controlled trials. In preflight mode it verifies that the Worker can see and select the requested model. Supplying a final `silver` or `copper` argument executes one live request. The response word does not occur in the prompt. Passing preflight alone does not measure a response. Live requests use the provider’s normal allowance and include network and service variability.
