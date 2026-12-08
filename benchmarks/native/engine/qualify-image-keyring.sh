#!/usr/bin/env bash
# Generate a synthetic key file using safeStorage or the Chromium v11 format.
# Restore and use it with Rust on a private bus and keyring.
set -euo pipefail
source="${1:?Pass --v11-fixture, --kwallet6-fixture, or a standalone Electron executable.}"
if [[ "$source" != --v11-fixture && "$source" != --kwallet6-fixture ]]; then
  source=$(realpath "$source")
  if [[ "$source" == /opt/AmpleFile/* ]]; then
    echo "Use --v11-fixture or a standalone Electron executable." >&2
    exit 2
  fi
fi
test_binary=$(realpath "${2:?Pass the compiled amplefile-engine Rust unit test executable.}")
work=$(mktemp -d "${TMPDIR:-/tmp}/amplefile-image-keyring-XXXXXXXX")
# Keep the D-Bus socket under the platform's sun_path limit.
if (( ${#work} > 95 )); then
  rm -rf "$work"
  work=$(mktemp -d /tmp/amplefile-image-keyring-XXXXXXXX)
fi
trap 'rm -rf "$work"' EXIT
mkdir -m 700 "$work"/{home,run,config,data,app,profile}
cat > "$work/app/package.json" <<'JSON'
{"name":"amplefile-desktop","productName":"AmpleFile","version":"0.4.1","main":"main.cjs"}
JSON
cat > "$work/app/main.cjs" <<'JS'
const {app,safeStorage}=require("electron");
const fs=require("node:fs");
app.setPath("userData",process.env.TEST_PROFILE);
app.setName("AmpleFile");
app.whenReady().then(async()=>{
  const cipher=await safeStorage.encryptStringAsync("af-synthetic-release-key");
  if (safeStorage.getSelectedStorageBackend() !== "gnome_libsecret") throw Error("Expected private GNOME keyring");
  fs.writeFileSync(process.env.AMPLEFILE_TEST_RELEASED_IMAGE_RECORD,cipher,{mode:0o600});
  console.log(JSON.stringify({test:"release-record",electron:process.versions.electron,backend:safeStorage.getSelectedStorageBackend(),format:cipher.subarray(0,3).toString(),bytes:cipher.length}));
  app.exit(0);
}).catch(error=>{console.error(error.message);app.exit(1)});
JS
cat > "$work/session.conf" <<CONFIG
<busconfig><type>session</type><listen>unix:path=$work/session</listen><auth>EXTERNAL</auth><policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>
CONFIG
env -i "HOME=$work/home" "XDG_RUNTIME_DIR=$work/run" "XDG_CONFIG_HOME=$work/config" "XDG_DATA_HOME=$work/data" "TEST_PROFILE=$work/profile" "AMPLEFILE_IMPORT_RELEASED_IMAGE_KEYS=$work/profile" "AMPLEFILE_TEST_RELEASED_IMAGE_RECORD=$work/profile/record.bin" "AMPLEFILE_KEYRING_TEST_DIR=$work" AMPLEFILE_PRIVATE_KEYRING_TEST=disposable-test LANG=C.UTF-8 PATH=/usr/bin:/bin xvfb-run -a -s '-noreset -screen 0 1152x768x24' dbus-run-session --config-file="$work/session.conf" -- bash -eu -s -- "$source" "$work" "$test_binary" <<'PROBE'
  printf %s synthetic-unlock > "$2/unlock"
  gnome-keyring-daemon --foreground --unlock --components=secrets < "$2/unlock" > "$2/keyring.log" 2>&1 &
  keyring=$!
  cleanup() {
    if [[ -v wallet ]]; then
      kill "$wallet" 2>/dev/null || true
      wait "$wallet" 2>/dev/null || true
    fi
    kill "$keyring" 2>/dev/null || true
    wait "$keyring" 2>/dev/null || true
  }
  trap cleanup EXIT
  for try in $(seq 1 100); do
    if gdbus call --session --dest org.freedesktop.secrets --object-path /org/freedesktop/secrets --method org.freedesktop.DBus.Peer.Ping >/dev/null 2>&1; then break; fi
    sleep 0.05
  done
  if [[ "$1" == --v11-fixture || "$1" == --kwallet6-fixture ]]; then
    # Electron uses the base64 text of 16 bytes as the PBKDF2 password.
    # Chromium 150 derives 16 bytes with PBKDF2-HMAC-SHA1 / saltysalt / 1.
    # OpenSSL supplies independent AES-128-CBC and PKCS#7 padding.
    pass=AAECAwQFBgcICQoLDA0ODw==
    if [[ "$1" == --kwallet6-fixture ]]; then
      # Use the KWallet 6 daemon with the disposable Secret Service collection.
      printf "[KSecretD]\nEnabled=false\n" > "$XDG_CONFIG_HOME/kwalletrc"
      kwalletd6 > "$2/kwallet.log" 2>&1 &
      wallet=$!
      ready=false
      for try in $(seq 1 100); do
        if gdbus call --session --dest org.kde.kwalletd6 --object-path /modules/kwalletd6 --method org.kde.KWallet.isEnabled >/dev/null 2>&1; then
          ready=true
          break
        fi
        if ! kill -0 "$wallet" 2>/dev/null; then break; fi
        sleep 0.05
      done
      if [[ "$ready" != true ]]; then
        cat "$2/kwallet.log" >&2
        echo "The private KWallet daemon did not start." >&2
        exit 1
      fi
      export KDE_SESSION_VERSION=6 AMPLEFILE_TEST_RELEASED_KWALLET=kwallet6
    fi
    key=$(python3 -c 'import hashlib, sys; print(hashlib.pbkdf2_hmac("sha1", sys.argv[1].encode(), b"saltysalt", 1, 16).hex())' "$pass")
    {
      printf v11
      printf %s af-synthetic-release-key | openssl enc -aes-128-cbc -K "$key" -iv 20202020202020202020202020202020
    } > "$AMPLEFILE_TEST_RELEASED_IMAGE_RECORD"
    if [[ "$1" == --v11-fixture ]]; then
      timeout 15 "$3" --ignored --exact image_provider::tests::unseeded_release_key_stays_on_disk
      printf %s "$pass" | secret-tool store --label="AmpleFile Safe Storage" application AmpleFile xdg:schema chrome_libsecret_os_crypt_password_v2
      timeout 15 "$3" --ignored --exact image_keyring::reading_a_legacy_key_leaves_its_marker_unchanged
    fi
    printf "%s\n" "Created a Chromium v11 record for the private $1 run."
  else
    "$1" --password-store=gnome-libsecret --disable-gpu "$2/app"
  fi
  timeout 30 "$3" --ignored --exact image_provider::tests::private_keyring_and_selection
  if [[ "$1" == --v11-fixture ]]; then
    gdbus call --session --dest org.freedesktop.secrets --object-path /org/freedesktop/secrets       --method org.freedesktop.Secret.Service.Lock "['/org/freedesktop/secrets/collection/login']"
    gdbus call --session --dest org.freedesktop.secrets       --object-path /org/freedesktop/secrets/collection/login       --method org.freedesktop.DBus.Properties.Get org.freedesktop.Secret.Collection Locked | grep -F '<true>'
    timeout 15 "$3" --ignored --exact image_keyring::locked_secret_service_refuses_to_save
  fi
PROBE
