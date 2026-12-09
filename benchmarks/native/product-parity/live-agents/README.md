# Live agent qualification on Linux

Measured on 2026-12-08 against the installed AmpleFile RPM `0.4.1-1` and
the `linux-0.4.1` tag at `a11465b3`. The release Settings window was
observed under Xvfb at 1280 × 800. The installs and turns used disposable
application data, HOME and XDG folders. The installs excluded system Node
and npm from PATH and disabled login-shell PATH discovery.

| Finding | Result |
| --- | --- |
| BE-ENG-006 | **Partial.** The official registry installs completed for both packages through the Rust Engine's Settings setup API. Pi completed a Worker Chat with a local model fixture using the managed runtime. Copilot 1.0.123 initialized ACP v1 using the managed runtime, advertised `copilot-login`, and returned `-32000 Authentication required` for `session/new`. The owner has no GitHub Copilot account. A hosted Pi turn was skipped because no provider was configured. [Final account status](../live-claude/README.md#account-isolation-and-turn-count) |
| BE-ENG-024 | A live Codex Worker started an AmpleFile background job that outlived the Codex process. Exactly one continuation on the same request returned the output and exit code. The protocol suite exercises native Claude Code and Antigravity completion, an opaque-ID disconnect and the Linux process exit fallback. The [Claude Code follow-up](../live-claude/background.md) qualified native waits and AmpleFile jobs on a signed-in Worker. Antigravity's live native wait still needs sign-in. |
| BE-ENG-113 | The [Claude Code follow-up](../live-claude/pictures.md) verified one picture on the original tool step and reran the stored-picture journey. A live ACP picture result still needs sign-in. |

## Registry and runtime evidence

The release installer stages Pi under `engine/tools/.pi-*`, runs the first
command and renames the stage to `engine/tools/pi`. It prepares Copilot by
selecting `github-copilot-cli` from the ACP registry and running the second
command. Both commands ran against the official registries with the npm
launcher from the installed RPM. The Rust setup API used the same sources,
checked the installed version and published the managed prefixes. The Rust
API runs npm with a fresh cache and disables lifecycle scripts and npm audits.

```sh
npm install --global --prefix "$pi_stage" --ignore-scripts @earendil-works/pi-coding-agent
npm install --global @github/copilot@1.0.123 --prefix "$engine_home/tools/github-copilot-cli/1.0.123/npm"
```

| Download or installed artifact | Version | License | SHA-256 |
| --- | --- | --- | --- |
| [Pi package metadata](https://registry.npmjs.org/@earendil-works%2Fpi-coding-agent/latest) | 1.8.0 | MIT package | `beda7a2e4aa59d4acbfb0c3df43d2dcf43a42cb74bf13c117adf62408a77aae5` |
| [ACP registry index](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json) | v1, Copilot 1.0.123 entry | Registry index, per-agent package licenses | `51a8ea25b5791a3899d05eaea1d1374263293a70be927d52a7aedb96b3cc5ab1` |
| [Node checksum manifest](https://nodejs.org/dist/v26.13.1/SHASUMS256.txt) | 26.13.1 | MIT and bundled third-party licenses | `41f4c8ff7c0634558469d6f6c8744cecf417d3fd0aed5c57b3c2c571335a62dc` |
| Node executable from the installed RPM | 26.13.1 | MIT and bundled third-party licenses | `d931c649850ffa7155b8ceffb400dc916ef325866e509cc52ae36e33e8fbb9a9` |
| npm CLI entry point from the installed RPM | 11.20.0 | Artistic-2.0 | `8e5f6f3429f8cdbe693cdc29904e9d5a7b127a494bd15c804bd54c7403bfcbe7` |
| Existing Codex CLI | 0.166.0-alpha.5.1 | Apache-2.0 source | `6253fb59fc4c21a9134b2f73237650eaec4a3d9380e5af12f3f1e9040dc24c14` |
| Existing Codex code-mode sidecar | 0.166.0-alpha.5.1 bundle | Apache-2.0 source | `aa2eadfab15534f066e37a6b1c32c09e02b1ad72677dce68a82770f77a6f97a6` |
| Existing Claude Code CLI | 2.1.339 | Anthropic Claude Code terms | `d75a18d2410ad9e4975803acf90135def745fa25a676baf84387265e82254bfe` |
| Existing GitHub CLI | 2.97.0 | MIT | `16fdbf30d6f97bc5b0fb94745e00fa06ae68beb6c6653d7f584b32602800397d` |

The [npm archive manifest](npm-archives.json) records source URLs, package
versions, declared licenses and SHA-256 over 123 distinct registry tarballs
from the npm cache. The Copilot packages refer to the GitHub Copilot CLI
License in their included `LICENSE.md`. The installed RPM already contained
Node. The official Linux x64 archive's published digest is
`518674de2b621728a5e4486f5fb3b7d2900bb3cc4aa97969edaa463db99f9778`.

A fresh Rust Engine used a sibling `node-runtime` assembled from those RPM
files. An allowlisted PATH provided `env`, `sh`, `bash` and `git`, with
no `node` or `npm`. The Engine received `harness_setup` with
`request.action=install` and polled `harness_setup_states` until each
managed install settled. The Pi turn reused the real
[Pi tool journey](../../engine/pi-native-tools/run.py) with the allowlisted
PATH in the isolated child. The model peer saw the catalog, executed
`orchestrator_capabilities` and returned “Verified native Pi tools.”
Copilot advanced through `initialize` to `session/new` without sending a
prompt or starting sign-in.

## Background work

The released `amplefile_engine_background_wait` registers vendor-native
work. The separate AmpleFile `job_start` tool owns a process and records the
output, exit status and History coverage for any provider's Chat.
[Released background job contract](../../../../docs/background-jobs.md)

| Harness | Signal and qualification |
| --- | --- |
| Claude Code | The release accepts a shell or Monitor task ID from `task_started` or `background_tasks_changed`. Claude describes the task ID, optional tool-use ID and background type. Its `task_notification` gives a terminal status, summary and output file. The documented start frame has no PID, and the output path alone has no completion or exit marker. The Engine consumes the stream and records the summary and status. The PID fallback applies when a transport explicitly supplies a pinnable PID. [Claude Code SDK event reference](https://code.claude.com/docs/en/agent-sdk/typescript#sdktasknotificationmessage) |
| Antigravity | The released ACP adapter retains non-daemon `execute` calls past the prompt. The Engine follows `toolCallId` through sparse `tool_call_update` events to `completed` or `failed` and keeps the supplied combined output and exit code. ACP v1 leaves `rawOutput` vendor-defined and exposes no generic post-disconnect task-status request. [ACP tool-call updates](https://agentclientprotocol.com/protocol/v1/tool-calls#updating) |
| Codex | The released background tool catalog uses AmpleFile jobs. A live Worker on `gpt-6.2-sol` invoked `job_start` with `wait=0` and a 45-second shell. The first turn settled after 7.683 seconds. The job exited about 43.6 seconds after the first turn settled, with code 0 and the marker `LIVE_JOB_RESULT_864`. The job recorded History coverage and exactly one `follow_up` delivery. The 3.285-second continuation replied with the marker and exit code. Both turns share one Chat and one request. |
| Pi and GitHub Copilot | The release offers AmpleFile `job_start` on these harnesses. The release does not offer the native background-wait tool on either. Copilot ACP initialization succeeded and its session required authentication. Pi's managed turn used a local model fixture. |

The first live Codex attempt exposed a missing vendor sidecar in the
isolated launch. After mounting the installed sidecar read-only, a second
attempt reached the AmpleFile tool but Codex's MCP approval request was
declined. The Engine now accepts the active Chat's per-call approval for its
own scoped MCP server. It replies without persisting an approval. The retry
started the job and its continuation settled. The turn budget was four
Codex turns including the two diagnostic turns and the continuation. Pi's
fixture used zero vendor turns.

The Codex login file was mounted read-only from its existing location.
The refresh endpoint override pointed to a closed loopback port. The
installed Claude Code reported signed out in isolation and its existing
access token was expired. GitHub CLI could not access its saved login from
the private D-Bus session. The Antigravity setup has no sign-in in a new
AmpleFile profile. No credential file was copied, moved or refreshed.

The owner signed Claude Code in for the follow-up. Live Copilot needs a
GitHub Copilot account, Antigravity needs sign-in in the disposable
AmpleFile profile, and a hosted Pi check needs a configured Pi provider.
**BE-ENG-121** remains partial in Engine5 for observation text and Wayland
and macOS action annotations. [Live Claude follow-up](../live-claude/README.md)

## Isolated window tools

The Xvfb picture checks used X11 tools extracted into the disposable build
area. All five RPM signatures and digests passed Fedora package verification.

| Fedora 44 artifact | License | SHA-256 |
| --- | --- | --- |
| [xdotool 3.20211022.1-10](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/x/xdotool-3.20211022.1-10.fc44.x86_64.rpm) | BSD-3-Clause | `3929732cd97c4ee487fba43b8b9b1a3d0a7c5a7d873db5d6eedfc60b6811fe07` |
| [libxdo 3.20211022.1-10](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/l/libxdo-3.20211022.1-10.fc44.x86_64.rpm) | BSD-3-Clause | `9b29cf648aee5ec31350fb416d1df37d2af55ef63bf77a72097befaa542ca324` |
| [openbox 3.6.1-30](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/o/openbox-3.6.1-30.fc44.x86_64.rpm) | GPL-2.0-or-later | `a929bae04b9aae5ee262f64329c12afda9a7629cddcb868d483b82d7907f72f8` |
| [openbox-libs 3.6.1-30](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/o/openbox-libs-3.6.1-30.fc44.x86_64.rpm) | GPL-2.0-or-later | `4036e57e71b2e5ea2424f4c26d6ae3e5809d46a50f18050f945727680e768e32` |
| [imlib2 1.12.5-2](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/i/imlib2-1.12.5-2.fc44.x86_64.rpm) | Imlib2 | `a014abd7682ffa7d49d047b10537eff151ce1bb82db00662259845c84fecb42a` |

The stored-picture replay in this run opened the Agent window and timed out
with zero fixture-color pixels. The independent accessibility replay stopped
on an AT-SPI node without the Action interface. The follow-up captured the
black initial frame, recovered paint with a window event, then verified
both Add to Folder and Show in Files. [Stored-picture replay](../live-claude/pictures.md#stored-picture-replay)
