import { useState, type MouseEvent, type ReactNode } from "react";
import { readStoredJsonValue, writeStoredJsonValue } from "../../lib/storage";

import "./file-manager-places.css";
import { useAiAgentApps } from "../../hooks/useAiAgentApps";
import { HarnessUpdate } from "../panes/HarnessUpdate";
import type { DriveRow, MountableVolume } from "./file-manager-drives";
import { DriveGlyph, EjectGlyph, SettingsGlyph, TrashGlyph } from "./file-manager-glyphs";

/**
 * The sidebar's Trash row and Drives section (docs/product-model.md, "The
 * file manager window"). The Trash opens the system Trash in the list area;
 * each drive opens in the computer place at its mount path, and an ejectable
 * one has an Eject button beside it.
 */

/** A sidebar row's click handlers: its own click, and ⌘-click (Ctrl-click) or a middle click for a new tab. */
interface SidebarOpenProps {
  onClick: (event: MouseEvent<HTMLElement>) => void;
  onMouseDown?: (event: MouseEvent<HTMLElement>) => void;
  onAuxClick?: (event: MouseEvent<HTMLElement>) => void;
}

export function SidebarTrashRow({ current, openProps }: { current: boolean; openProps: SidebarOpenProps }) {
  return <li><button type="button" className={`fm-sidebar-item${current ? " is-current" : ""}`} aria-current={current ? "page" : undefined} {...openProps}>
    <span className="fm-sidebar-icon"><TrashGlyph /></span>
    <span className="fm-sidebar-name">Trash</span>
  </button></li>;
}

const hiddenUpdatesKey = "amplefile.file-manager.hidden-app-updates.v1";
function readHiddenUpdates(): Record<string, string> {
  return readStoredJsonValue(hiddenUpdatesKey, value => value && typeof value === "object" && !Array.isArray(value)
    ? Object.fromEntries(Object.entries(value).filter(([, version]) => typeof version === "string")) as Record<string, string> : {}, {});
}

/** Available provider updates sit above AmpleFile’s update and Settings. */
export function SidebarFoot({ update, fixture, onOpenSettings }: { update: ReactNode; fixture: boolean; onOpenSettings: () => void }) {
  const { harnesses } = useAiAgentApps(fixture, true);
  const [hidden, setHidden] = useState(readHiddenUpdates);
  // A hidden update stays hidden until a newer version arrives; Settings still offers it.
  const shown = harnesses?.filter(app => app.update && (app.update.phase !== "available" || hidden[app.id] !== (app.update.version ?? "")));
  function hide(app: string, version = "") {
    const next = { ...hidden, [app]: version };
    setHidden(next);
    writeStoredJsonValue(hiddenUpdatesKey, next);
  }
  return <div className="fm-sidebar-foot">
    {shown?.map(app => <HarnessUpdate key={app.id} app={app} sidebar onHide={() => hide(app.id, app.update?.version)} />)}
    {update}
    <button type="button" className="fm-sidebar-item" data-tour-target="settings" onClick={onOpenSettings}>
      <span className="fm-sidebar-icon"><SettingsGlyph /></span>
      <span className="fm-sidebar-name">Settings</span>
    </button>
  </div>;
}

export function SidebarDrives({ rows, currentKey, ejecting, openProps, onEject, mountable, mounting, onMount }: {
  rows: readonly DriveRow[];
  /** The row holding the folder shown, if any. */
  currentKey: string | null;
  /** The drive being ejected, whose button waits. */
  ejecting: string | null;
  /** Opening a drive: its row's click, and ⌘-click (Ctrl-click) or a middle click for a new tab. */
  openProps: (row: DriveRow) => SidebarOpenProps;
  onEject: (row: DriveRow) => void;
  mountable: readonly MountableVolume[];
  mounting: string | null;
  onMount: (volume: MountableVolume) => void;
}) {
  return <>
    <div className="fm-sidebar-heading"><span id="fm-drives-heading">Drives</span></div>
    <ul className="fm-sidebar-list" aria-labelledby="fm-drives-heading">
      {rows.map((row) => {
        const current = currentKey === row.key;
        return <li key={row.key} className={`fm-drive${row.ejectable ? " is-ejectable" : ""}`}>
          <button type="button" className={`fm-sidebar-item${current ? " is-current" : ""}`} aria-current={current ? "page" : undefined} title={row.detail ? `${row.name}\n${row.detail}` : row.name} {...openProps(row)}>
            <span className="fm-sidebar-icon"><DriveGlyph removable={row.ejectable} /></span>
            <span className="fm-sidebar-name">{row.name}</span>
          </button>
          {row.ejectable ? <button type="button" className="fm-eject" aria-label={`Eject ${row.name}`} title={`Eject “${row.name}”`} disabled={ejecting !== null} onClick={() => onEject(row)}><EjectGlyph /></button> : null}
        </li>;
      })}
      {mountable.map((volume) => <li key={volume.id} className="fm-drive">
        <button type="button" className="fm-sidebar-item" title={`Mount “${volume.name}”`} aria-label={`Mount ${volume.name}`} disabled={mounting !== null} onClick={() => onMount(volume)}>
          <span className="fm-sidebar-icon"><DriveGlyph removable /></span>
          <span className="fm-sidebar-name">{mounting === volume.id ? `Mounting ${volume.name}…` : volume.name}</span>
        </button>
      </li>)}
    </ul>
  </>;
}
