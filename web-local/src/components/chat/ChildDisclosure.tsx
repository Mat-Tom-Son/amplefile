import { ChevronRight16Regular } from "@fluentui/react-icons";

export function ChildDisclosure({ title, open, onToggle }: { title: string; open: boolean; onToggle: () => void }) {
  return <button type="button" className="child-disclosure" aria-expanded={open}
    aria-label={`${open ? "Hide" : "Show"} Children of ${title}`} onClick={onToggle}>
    <ChevronRight16Regular aria-hidden="true" />
  </button>;
}
