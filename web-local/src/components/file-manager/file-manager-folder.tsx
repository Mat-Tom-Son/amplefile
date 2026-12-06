import type { CSSProperties, ReactNode } from "react";

import { ConnectedFolderIconGlyph } from "../chrome/common";
import type { FolderLook } from "./FileEntries";
import type { ConnectedFolderIconOption } from "../../connected-folder-icons";

/**
 * A Connected Folder's folder in its own color, with the icon chosen in Customize
 * Connected Folder stamped on its front, the way macOS lets a folder carry a
 * symbol. A Connected Folder nobody gave an icon shows a plain tinted folder.
 */
export function TintedFolder({ color, symbol }: { color: string; symbol?: ConnectedFolderIconOption["Icon"] | null }) {
  return <span className="fm-ic fm-ic-folder is-tinted" style={{ "--fold-base": color } as CSSProperties} aria-hidden="true">
    {symbol ? <span className="fm-folder-symbol"><ConnectedFolderIconGlyph icon={symbol} size={16} /></span> : null}
  </span>;
}

/** The folder identity beside a Chat or tab title, with space for a Chat's activity badge. */
export function FolderIdentityIcon({ look, children }: { look?: FolderLook; children?: ReactNode }) {
  const SymbolIcon = look?.symbol;
  return <span className={`fm-folder-identity${SymbolIcon ? " has-symbol" : ""}`}
    style={SymbolIcon ? { "--fm-symbol-color": look.color } as CSSProperties : undefined} aria-hidden="true">
    {SymbolIcon ? <SymbolIcon filled /> : look ? <TintedFolder color={look.color} /> : <span className="fm-ic fm-ic-folder" />}
    {children}
  </span>;
}
