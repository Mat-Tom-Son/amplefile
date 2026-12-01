import assert from "node:assert/strict";
import test from "node:test";
import { linuxPowerSaver, pauseForSystemPower } from "../desktop/src/index-power.js";

test("background search follows Energy Saver and the discharging battery threshold", () => {
  assert.equal(pauseForSystemPower(false, true, 19), true);
  assert.equal(pauseForSystemPower(false, true, 20), false);
  assert.equal(pauseForSystemPower(false, false, 19), false);
  assert.equal(pauseForSystemPower(false, true, undefined), false);
  assert.equal(pauseForSystemPower(true, false, 100), true);
  assert.equal(pauseForSystemPower(true, true, 88), true);
});

test("Linux reads the desktop power profile on the system bus, including without powerprofilesctl", async () => {
  for (const service of ["org.freedesktop.UPower.PowerProfiles", "net.hadess.PowerProfiles"]) {
    for (const profile of ["power-saver", "balanced", "performance"]) {
      const saving = await linuxPowerSaver(async (command, args) => {
        assert.equal(command, "gdbus");
        if (!args.includes(service)) return "";
        assert.deepEqual(args, ["call", "--system", "--dest", service, "--object-path",
          `/${service.replaceAll(".", "/")}`, "--method", "org.freedesktop.DBus.Properties.Get", service, "ActiveProfile"]);
        return `(<'${profile}'>,)`;
      });
      assert.equal(saving, profile === "power-saver");
    }
  }
  assert.equal(await linuxPowerSaver(async (command) => command === "powerprofilesctl" ? "power-saver\n" : ""), true);
  assert.equal(await linuxPowerSaver(async () => ""), false);
});
