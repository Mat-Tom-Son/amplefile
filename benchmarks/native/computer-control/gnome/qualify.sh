#!/usr/bin/env bash
# Run as uid 1000 in the dedicated Ubuntu/Fedora GNOME image, with only the
# repository mounted. Never forward the person's session or system bus.
set -euo pipefail
test -f /run/.containerenv || test -f /.dockerenv
test "${AMPLEFILE_ISOLATED_GNOME_TEST:-}" = 1
test "$(id -u)" = 1000
test ! -e /tmp/amplefile-input-fixture
setsid bash /work/scripts/linux-wayland-probe/gnome-session.sh > /tmp/gnome-session.log 2>&1 &
desktop=$!
cleanup() {
  local result=$?
  trap - EXIT
  if (( result != 0 )); then
    tail -c 12000 /tmp/gnome-session.log /tmp/gnome-shell.log /tmp/login-services.log \
      /tmp/pipewire.log /tmp/wireplumber.log 2>/dev/null || true
  fi
  if [[ -n ${desktop_app:-} ]]; then
    timeout 5 /qual/amplefile-desktop --quit || true
    kill "$desktop_app" 2>/dev/null || true
  fi
  if [[ -n ${fixture:-} ]]; then
    kill "$fixture" 2>/dev/null || true
  fi
  kill -- -"$desktop" 2>/dev/null || true
  for attempt in {1..50}; do
    kill -0 "$desktop" 2>/dev/null || break
    sleep 0.1
  done
  kill -KILL -- -"$desktop" 2>/dev/null || true
  wait "$desktop" 2>/dev/null || true
  exit "$result"
}
trap cleanup EXIT
ready=0
for attempt in {1..150}; do
  if ! kill -0 "$desktop" 2>/dev/null; then
    cat /tmp/gnome-session.log /tmp/gnome-shell.log /tmp/login-services.log 2>/dev/null || true
    exit 1
  fi
  if test -f /tmp/amplefile-session.env; then
    source /tmp/amplefile-session.env
    if python3 /work/scripts/linux-wayland-probe/portal-test-ui.py desktop-ready >/tmp/desktop-ready.log 2>&1; then
      if gdbus call --session --dest org.gnome.ScreenSaver --object-path /org/gnome/ScreenSaver --method org.gnome.ScreenSaver.GetActive >/tmp/screensaver-ready.log 2>&1; then ready=1; break; fi
    fi
  fi
  sleep 0.2
done
if test "$ready" != 1; then
  cat /tmp/desktop-ready.log /tmp/screensaver-ready.log /tmp/gnome-session.log 2>/dev/null || true
  exit 1
fi
source /tmp/amplefile-session.env
if [[ ${AMPLEFILE_WAYLAND_TEST_END:-} == settings-cancel ]]; then
  export AMPLEFILE_DESKTOP_STATE_DIR=/tmp/amplefile-settings-profile
  mkdir -m 700 "$AMPLEFILE_DESKTOP_STATE_DIR" /tmp/amplefile-settings-folder
  gsettings set org.gnome.desktop.interface toolkit-accessibility true
  gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus \
    --method org.freedesktop.DBus.Properties.Set org.a11y.Status IsEnabled '<true>' >/dev/null
  /qual/amplefile-desktop /tmp/amplefile-settings-folder >/tmp/settings-app.log 2>&1 &
  desktop_app=$!
  driver=(python3 /work/scripts/linux-wayland-probe/portal-test-ui.py)
  "${driver[@]}" settings-start "$desktop_app"
  "${driver[@]}" wait
  "${driver[@]}" settings-stop "$desktop_app"
  "${driver[@]}" closed
  echo 'PASS Stop Sharing in Settings closes the real GNOME chooser.'
fi
python3 /work/scripts/linux-wayland-probe/input-fixture.py >/tmp/fixture.log 2>&1 &
fixture=$!
for _ in {1..100}; do test -f /tmp/amplefile-input-fixture/events.json && break; sleep .1; done
if [[ ${AMPLEFILE_WAYLAND_TEST_END:-} == settings-cancel ]]; then
  AMPLEFILE_TEST_WAYLAND_OUTLINE=1 /qual/private_display "$fixture"
  exit 0
fi
python3 /work/scripts/linux-wayland-probe/portal-test-ui.py choose-input >/tmp/chooser.log 2>&1 &
chooser=$!
set +e
timeout 90 /qual/private_wayland >/tmp/proof.json
result=$?
set -e
if (( result != 0 )); then cat /tmp/chooser.log /tmp/fixture.log >&2; exit "$result"; fi
wait "$chooser"
cat /tmp/proof.json
