# Live Claude Code qualification on Linux

The lane started at `7fae869f` on `codex/rust-rebuild` and used the
installed `amplefile-desktop 0.4.1-1` RPM and the `linux-0.4.1` tag
at `a11465b3`.

| Register ID | Outcome |
| --- | --- |
| BE-ENG-024 | **Closed** for the Worker catalog and wait criterion. Live Claude Code native waits settled on the original Bash step. AmpleFile-owned jobs outlived Claude and delivered their output and status once. A signed-in Antigravity native wait remains unqualified. [Background evidence](background.md) |
| BE-ENG-113 | **Closed** for the same-step criterion. Live Claude Code produced one picture-bearing tool step with a fixture image backend. Both windows rendered the picture once. The stored-picture journey passed after a resize triggered paint. A live ACP picture flow still needs vendor sign-in. [Picture evidence](pictures.md) |
| BE-ENG-006 | **Partial.** The prior run proved Pi and Copilot installation and launch with packaged Node and npm and system Node and npm excluded from PATH. Pi ran a Worker Chat against a local model. Live Copilot is blocked by the absence of a GitHub Copilot account. Pi had no configured hosted login, so this lane skipped a hosted Pi turn. [Registry and managed runtime evidence](../live-agents/README.md#registry-and-runtime-evidence) |

## Account isolation and turn count

The Engine, desktop and release observations used disposable profiles,
HOME and XDG directories, and private D-Bus sessions. Claude Code's
original configuration and account files were mounted read-only at their
original paths. The test overlaid only the project-session and
shell-snapshot directories with empty writable fixture directories. Claude
Code's own `auth status` reported a first-party `claude.ai` login there.
The CLI version was 2.1.340 and its already-installed binary had SHA-256
`cbb5466c580f0d0dbff671571eba215867736d43af8e7b894446fd4393aac5b4`.
Its license is the Anthropic Claude Code terms. The credential files were
left in place.

The proxy forwarded 12 Worker prompts on the `haiku` alias, which resolved
to `claude-haiku-5-5`. Four covered native waits, including a diagnostic
run where the fixture's first bubblewrap setup denied shell redirection
to `/dev/null`. The other runs used a private `/dev`. Seven prompts
covered managed jobs, including the first diagnostic job and the three
successful follow-ups. One prompt covered the picture.

Pi's default agent configuration contained zero saved authentication
entries and no model-provider overrides. No conventional hosted provider
key variables were present in the launch context. Copilot stopped at
`session/new` with ACP `-32000 Authentication required` in the prior
managed-runtime run. No package installation or AI account sign-in was
repeated for this lane.

## Window tooling

The replay used extracted RPMs from Fedora 44 with signature and digest
verification. The files stayed in the disposable build area.

| Artifact | License | SHA-256 |
| --- | --- | --- |
| [xdotool 3.20211022.1-10](https://dl.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/x/xdotool-3.20211022.1-10.fc44.x86_64.rpm) | BSD-3-Clause | `3929732cd97c4ee487fba43b8b9b1a3d0a7c5a7d873db5d6eedfc60b6811fe07` |
| [libxdo 3.20211022.1-10](https://dl.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/l/libxdo-3.20211022.1-10.fc44.x86_64.rpm) | BSD-3-Clause | `9b29cf648aee5ec31350fb416d1df37d2af55ef63bf77a72097befaa542ca324` |
| [openbox 3.6.1-30](https://dl.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/o/openbox-3.6.1-30.fc44.x86_64.rpm) | GPL-2.0-or-later | `a929bae04b9aae5ee262f64329c12afda9a7629cddcb868d483b82d7907f72f8` |
| [openbox-libs 3.6.1-30](https://dl.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/o/openbox-libs-3.6.1-30.fc44.x86_64.rpm) | GPL-2.0-or-later | `4036e57e71b2e5ea2424f4c26d6ae3e5809d46a50f18050f945727680e768e32` |
| [imlib2 1.12.5-2](https://dl.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/i/imlib2-1.12.5-2.fc44.x86_64.rpm) | Imlib2 | `a014abd7682ffa7d49d047b10537eff151ce1bb82db00662259845c84fecb42a` |
