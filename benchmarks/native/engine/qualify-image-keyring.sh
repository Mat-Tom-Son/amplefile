#!/usr/bin/env bash
# Generate one synthetic key with released Electron safeStorage, restore it
# with Rust on a private bus/keyring, prove use and removal without a model call.
set -euo pipefail
electron=$(realpath "${1:?Pass the released Electron executable.}")
test_binary=$(realpath "${2:?Pass the compiled amplefile-engine Rust unit test executable.}")
work=$(mktemp -d /tmp/amplefile-image-keyring-XXXXXXXX)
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
env -i "HOME=$work/home" "XDG_RUNTIME_DIR=$work/run" "XDG_CONFIG_HOME=$work/config" "XDG_DATA_HOME=$work/data" "TEST_PROFILE=$work/profile" "AMPLEFILE_TEST_RELEASED_IMAGE_RECORD=$work/profile/record.bin" AMPLEFILE_PRIVATE_KEYRING_TEST=disposable-test LANG=C.UTF-8 PATH=/usr/bin:/bin xvfb-run -d -s '-noreset -screen 0 1152x768x24' dbus-run-session -- bash -eu -c '
  printf "%s" synthetic-unlock | gnome-keyring-daemon --unlock --components=secrets >/dev/null
  gnome-keyring-daemon --start --components=secrets >/dev/null
  "$1" --password-store=gnome-libsecret --disable-gpu "$2/app"
  "$3" --ignored --exact image_provider::tests::private_keyring_and_selection
' _ "$electron" "$work" "$test_binary"
