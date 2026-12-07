import { Link2, X } from "../chrome/icons";
import { FileTypeIcon } from "../tree/FileTypeIcon";

export function AttachmentChip({ path, name, onRemove, link }: {
  path: string;
  name: string;
  link?: boolean;
  onRemove: () => void;
}) {
  return <div className="context-chip" title={path}>
    <span className="context-chip-main">
      {link ? <Link2 size={13} aria-hidden="true" /> : <FileTypeIcon path={path} />}
      <span className="context-chip-name">{name}</span>
    </span>
    <button className="context-chip-remove" type="button" onClick={onRemove} aria-label={`Remove ${name}`}>
      <X size={12} />
    </button>
  </div>;
}
