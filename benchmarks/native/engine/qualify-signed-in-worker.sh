#!/usr/bin/env bash
# One opt-in real vendor turn. The host and vendor share a private temporary
# HOME in RAM. Only the requested account's sign-in is available.
set -euo pipefail
mode=${1:?Choose catalog, reply, timeout, isolated, signedout or untrusted}
harness=${2:?Choose claudeAgent, codex, antigravity, copilot or pi}
bin=$(realpath "${3:?Pass the directory containing amplefile, amplefile-engine, and examples/signed_in_worker}")
profile=$(realpath "${4:?Pass the installed AmpleFile profile}")
case "$mode" in catalog|reply|metadata|timeout|isolated|untrusted|signedout|codex-timing);; *) exit 2 ;; esac
case "$harness" in claudeAgent|codex|antigravity|copilot|pi);; *) exit 2 ;; esac
if [[ "$harness" != antigravity && "$harness" != codex && "$mode" =~ ^(isolated|untrusted)$ ]]; then exit 2; fi
if [[ "$mode" == timeout && "$harness" != claudeAgent ]]; then exit 2; fi
if [[ "$mode" =~ ^(signedout|codex-timing)$ && "$harness" != codex ]]; then exit 2; fi
scratch=/probe/home
args=(--unshare-user --unshare-ipc --unshare-uts --unshare-pid --die-with-parent --new-session --clearenv --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib64 /lib64 --symlink usr/lib /lib --ro-bind /etc /etc --dev /dev --proc /proc --tmpfs /tmp --tmpfs /run --tmpfs /probe --dir /seed --dir /suite --ro-bind "$bin/examples/signed_in_worker" /suite/signed_in_worker --ro-bind "$bin/amplefile-engine" /suite/amplefile-engine --ro-bind "$bin/amplefile" /suite/amplefile --setenv HOME "$scratch" --setenv PATH "$scratch/.local/bin:$scratch/bin:/usr/local/bin:/usr/bin:/bin" --setenv LANG C.UTF-8 --setenv XDG_CONFIG_HOME "$scratch/.config" --setenv XDG_DATA_HOME "$scratch/.local/share" --setenv XDG_CACHE_HOME "$scratch/.cache" --setenv AMPLEFILE_DISPOSABLE_SIGNED_IN_TEST 1)
for d in /run/systemd/resolve /run/NetworkManager; do [[ ! -d $d ]] || args+=(--ro-bind "$d" "$d"); done
digest=$(printf antigravity | sha256sum | cut -d' ' -f1)
case "$harness" in
  antigravity)
    tools="$profile/engine/tools/antigravity-acp/linux-x64"
    secret="$profile/engine/userdata/providers/antigravity/$digest/antigravity-acp/antigravity-oauth-token"
    args+=(--ro-bind "$tools" "$scratch/.config/AmpleFile/engine/tools/antigravity-acp/linux-x64" --ro-bind "$secret" /seed/agy-login)
    ;;
  claudeAgent)
    # Compare the unmodified vendor's effective credential source and account. Its
    # JSON may contain email and org IDs, so only a digest crosses the namespace.
    # A site with gateway or alternate credentials needs its own isolated fixture.
    if [[ "$mode" != timeout ]]; then
      scope_fingerprint='import sys,json,hashlib;x=json.load(sys.stdin);keys=["loggedIn","authMethod","apiProvider","email","orgId","loginExpiresAt"];print(hashlib.sha256(json.dumps([x.get(k) for k in keys]).encode()).hexdigest())'
      grant=$(claude auth status --json | python3 -c "$scope_fingerprint")
      args+=(--setenv AMPLEFILE_EXPECTED_CLAUDE_GRANT "$grant" --setenv AMPLEFILE_COMPARE_CLAUDE_STATUS "$scope_fingerprint")
      args+=(--ro-bind "$(realpath "$(command -v claude)")" "$scratch/.local/bin/claude")
      [[ ! -f $HOME/.claude.json ]] || args+=(--ro-bind "$HOME/.claude.json" /seed/claude-profile)
      [[ ! -f $HOME/.claude/.credentials.json ]] || args+=(--ro-bind "$HOME/.claude/.credentials.json" /seed/claude-login)
    fi
    ;;
  codex)
    user_auth="${CODEX_HOME:-$HOME/.codex}/auth.json"
    [[ "$mode" == signedout || ! -f $user_auth ]] || args+=(--ro-bind "$user_auth" /seed/codex-login)
    # Niri launches the real desktop with this PATH. The hosting ChatGPT shell
    # also includes its own private Codex; do not invent a user CLI symlink for it.
    managed="$profile/engine/tools/codex"
    if [[ -f "$managed/active.json" ]]; then
      args+=(--ro-bind "$managed" "$scratch/.config/AmpleFile/engine/tools/codex" --setenv AMPLEFILE_TEST_RELEASE_CODEX 1)
    fi
    if [[ "$mode" != codex-timing && -x "$HOME/.local/bin/codex" ]]; then
      args+=(--ro-bind "$(realpath "$HOME/.local/bin/codex")" "$scratch/.local/bin/codex")
    fi
    ;;
  copilot|pi)
    if command -v "$harness" >/dev/null && ! [[ "$(realpath "$(command -v "$harness")")" == */copilot-shim/* ]]; then
      args+=(--ro-bind "$(realpath "$(command -v "$harness")")" "$scratch/.local/bin/$harness")
    fi
    ;;
esac
if [[ $mode == isolated ]]; then args+=(--setenv AMPLEFILE_STATE_DIR "$scratch/.config/AmpleFile Rust Development"); fi
exec bwrap "${args[@]}" sh -eu -c '
  umask 077
  mkdir -p /probe/home /probe/folder
  if [ "$2" = antigravity ]; then
    dir=/probe/home/.config/AmpleFile/engine
    dst="$dir/userdata/providers/antigravity/$3/antigravity-acp"
    mkdir -p "$dst"
    instance="{\"driver\":\"antigravity\",\"enabled\":true,\"config\":{}}"
    if [ "$1" = untrusted ]; then
      cp /usr/bin/true /probe/folder/tool
      instance="{\"driver\":\"antigravity\",\"enabled\":true,\"config\":{\"binaryPath\":\"/probe/folder/tool\"}}"
    fi
    printf "%s\n" "{\"providerInstances\":{\"antigravity\":$instance}}" > "$dir/userdata/settings.json"
    printf "%s\n" "{\"auth\":{\"type\":\"oauth-personal\"}}" > "$dst/settings.json"
    cp /seed/agy-login "$dst/antigravity-oauth-token"
  fi
  if [ "$2" = codex ] && [ "${AMPLEFILE_TEST_RELEASE_CODEX:-}" = 1 ]; then
    dir="$HOME/.config/AmpleFile/engine"
    mkdir -p "$dir/userdata"
    conf="{\"setupMode\":\"managed\",\"homePath\":\"$dir/codex-managed\"}"
    if [ "$1" = untrusted ]; then
      cp /usr/bin/true /probe/folder/tool
      conf="{\"setupMode\":\"managed\",\"binaryPath\":\"/probe/folder/tool\"}"
    fi
    printf "%s\n" "{\"providerInstances\":{\"codex\":{\"enabled\":true,\"driver\":\"codex\",\"config\":$conf}}}" > "$dir/userdata/settings.json"
  fi
  if [ -r /seed/claude-login ]; then
    mkdir -m 700 "$HOME/.claude"
    python3 -c "import json,pathlib;h=pathlib.Path.home();src=json.load(open(\"/seed/claude-login\"));(h/\".claude/.credentials.json\").write_text(json.dumps({k:v for k,v in src.items() if k==\"claudeAiOauth\"})); src=json.load(open(\"/seed/claude-profile\")) if pathlib.Path(\"/seed/claude-profile\").is_file() else {}; (h/\".claude.json\").write_text(json.dumps({k:v for k,v in src.items() if k in [\"hasCompletedOnboarding\",\"oauthAccount\",\"installMethod\",\"autoUpdates\"]}))"
  fi
  if [ "$1" = timeout ]; then
    mkdir -p "$HOME/.local/bin"
    cat > "$HOME/.local/bin/claude" <<\VENDOR
#!/bin/sh
if [ "$1" = auth ]; then
    echo "{\"loggedIn\":true}"
else
    exec sleep 120
fi
VENDOR
    chmod +x "$HOME/.local/bin/claude"
    exec /suite/signed_in_worker timeout claudeAgent
  fi
  if [ "$2" = claudeAgent ]; then
    mkdir -p /probe/compare/.claude
    if [ -r "$HOME/.claude.json" ]; then cp "$HOME/.claude.json" /probe/compare; fi
    if [ -r "$HOME/.claude/.credentials.json" ]; then cp "$HOME/.claude/.credentials.json" /probe/compare/.claude; fi
    current=$(HOME=/probe/compare XDG_CONFIG_HOME=/probe/compare/.config XDG_DATA_HOME=/probe/compare/.local/share XDG_CACHE_HOME=/probe/compare/.cache claude auth status --json | python3 -c "$AMPLEFILE_COMPARE_CLAUDE_STATUS")
    if [ "$current" != "$AMPLEFILE_EXPECTED_CLAUDE_GRANT" ]; then
      echo "The private fixture does not match Claude Code’s normal credential source, account and login expiry." >&2
      exit 1
    fi
    unset AMPLEFILE_COMPARE_CLAUDE_STATUS AMPLEFILE_EXPECTED_CLAUDE_GRANT
    echo "Claude Code reported the same credential source, account and login expiry inside and outside the private profile." >&2
  fi
  if [ -r /seed/codex-login ]; then mkdir -m 700 "$HOME/.codex"; cp /seed/codex-login "$HOME/.codex/auth.json"; fi
  if [ "$1" = signedout ]; then exec /suite/signed_in_worker catalog "$2"; fi
  if [ "$1" = codex-timing ]; then
    # Give both hosts the identical standalone runtime for a latency comparison.
    # Earlier native hosts could resolve it only when placed on their normal PATH.
    python3 -c "import pathlib,json;p=pathlib.Path.home();d=p/\".config/AmpleFile/engine/tools/codex\";version=json.loads((d/\"active.json\").read_text())[\"version\"];slot=p/\".local/bin/codex\";slot.parent.mkdir(parents=True,exist_ok=True);slot.symlink_to(d/version/\"bin/codex\")"
    exec /suite/signed_in_worker catalog "$2"
  fi
  exec /suite/signed_in_worker "$1" "$2"
' _ "$mode" "$harness" "$digest"
