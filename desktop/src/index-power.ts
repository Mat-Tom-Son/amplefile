// The index samples system power only while there is background work. Electron
// supplies immediate plug/unplug and wake events. Native readings also detect
// battery percentage and a changed energy-saving setting between those events.
import type { EventEmitter } from "node:events";
import { execFile } from "node:child_process";
import { readFile, readdir } from "node:fs/promises";
import { join } from "node:path";
import { promisify } from "node:util";
export function pauseForSystemPower(lowPower: boolean, discharging: boolean, percent?: number): boolean {
  return lowPower || (discharging && percent !== undefined && percent < 20);
}

const execute = promisify(execFile);
async function output(command: string, args: string[]) {
  return (await execute(command, args, { timeout: 3500, maxBuffer: 64 * 1024, windowsHide: true }).catch(() => ({ stdout: "" }))).stdout;
}

async function read(): Promise<boolean> {
  if (process.platform === "darwin") {
    const [settings, battery] = await Promise.all([output("/usr/bin/pmset", ["-g"]), output("/usr/bin/pmset", ["-g", "batt"])]);
    return pauseForSystemPower(/^\s*(?:lowpowermode|powermode)\s+1\b/mu.test(settings),
      battery.includes("'Battery Power'"), Number(/(\d+)%/u.exec(battery)?.[1]));
  }
  if (process.platform === "win32") {
    // GetSystemPowerStatus includes Windows Energy Saver in byte 3.
    const script = `Add-Type -Namespace AmpleFile -Name Power -MemberDefinition '[System.Runtime.InteropServices.DllImport("kernel32.dll")] public static extern bool GetSystemPowerStatus([System.Runtime.InteropServices.Out] byte[] status);'; $s=New-Object byte[] 12; if ([AmpleFile.Power]::GetSystemPowerStatus($s)) { Write-Output ("{0} {1} {2}" -f $s[0],$s[2],$s[3]) }`;
    const values = (await output("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", script])).trim().split(/\s+/u).map(Number);
    return pauseForSystemPower(values[2] === 1, values[0] === 0, values[1]);
  }
  if (process.platform === "linux") {
    if ((await output("powerprofilesctl", ["get"])).trim() === "power-saver") return true;
    const base = "/sys/class/power_supply";
    for (const device of await readdir(base).catch(() => [])) {
      const property = (name: string) => readFile(join(base, device, name), "utf8").catch(() => "");
      if ((await property("status")).trim() !== "Discharging") continue;
      const capacity = (await property("capacity")).trim();
      if (capacity && pauseForSystemPower(false, true, Number(capacity))) return true;
    }
  }
  return false;
}

export function desktopIndexPower(source: EventEmitter) {
  function subscribe(refresh: () => void) {
    const events = ["on-ac", "on-battery", "resume", "speed-limit-change"] as const;
    for (const name of events) source.on(name, refresh);
    return () => { for (const name of events) source.removeListener(name, refresh); };
  }
  return { read, subscribe };
}
