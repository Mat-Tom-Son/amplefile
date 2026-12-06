import { useEffect, useId, useMemo, useRef, useState, type ClipboardEventHandler, type RefObject } from "react";
import { activeFolderMention, insertFolderMention, matchingMentionFolders } from "../../lib/folder-mentions";
import { desktopShortcutModifierKey, desktopShortcutText } from "../../lib/keyboard";
import { desktopPlatform } from "../../lib/platform";
import { moveComposerOption } from "../../lib/menu-navigation";
import { ArrowUp, Square } from "../chrome/icons";
import { FolderMentionMenu, type MentionFolderOption } from "./FolderMentionMenu";

type Action = () => void;
interface ComposerProps {
  actor: "Worker" | "AmpleFile Agent";
  inputRef: RefObject<HTMLTextAreaElement | null>;
  value: string;
  onChange: (value: string) => void;
  folders: readonly MentionFolderOption[];
  onPaste?: ClipboardEventHandler<HTMLTextAreaElement>;
  onSend: Action;
  onStop?: Action;
  onStopWaiting?: Action;
  onSteer?: Action;
  onQueue?: Action;
  onEditQueued?: Action;
  disabled?: boolean;
  stopping?: boolean;
  active?: boolean;
}

/** The available delivery actions come from the turn being shown. Keys and buttons
 * resolve to the same action, including when a draft can only go with a later turn. */
export function ChatComposer({ actor, inputRef, value, onChange, folders, onPaste, onSend, onStop,
  onSteer, onQueue, onEditQueued, disabled, stopping, onStopWaiting, active = true }: ComposerProps) {
  const id = useId();
  const [caret, setCaret] = useState(0);
  const [index, setIndex] = useState(0);
  const [dismissed, setDismissed] = useState<string | null>(null);
  const mention = folders.length ? activeFolderMention(value, caret) : null;
  const query = mention?.query;
  const options = useMemo(() => query === undefined ? [] : matchingMentionFolders(folders, query), [folders, query]);
  const key = mention ? `${mention.start}:${value}` : null;
  const open = options.length > 0 && key !== dismissed;
  const selected = Math.min(index, options.length - 1);
  const popover = actor === "AmpleFile Agent";
  const label = `Message ${actor}`;
  const hasText = Boolean(value.trim());
  const platform = desktopPlatform() ?? "darwin";
  const modifier = desktopShortcutModifierKey(platform);
  const queueKey = desktopShortcutText([modifier, "Enter"], platform);
  const stopKey = desktopShortcutText([modifier, "."], platform);
  const stopLabel = stopping ? "Stopping" : popover ? "Stop" : "Stop Worker";
  const stop = useRef(onStop);
  stop.current = onStop ?? onStopWaiting;
  const canStop = Boolean(onStop ?? onStopWaiting) && !stopping && active;
  useEffect(() => {
    if (!canStop) return;
    const handleKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing || event.altKey || event.shiftKey || !(event.metaKey || event.ctrlKey) || event.key !== ".") return;
      event.preventDefault();
      stop.current?.();
    };
    window.addEventListener("keydown", handleKey);
    return () => window.removeEventListener("keydown", handleKey);
  }, [canStop]);
  useEffect(() => { setIndex(0); }, [mention?.start, query]);

  function run(action?: Action) {
    inputRef.current?.focus();
    action?.();
  }

  function choose(folder: MentionFolderOption) {
    if (!mention) return;
    const next = insertFolderMention(value, mention, folder);
    onChange(next.value);
    setCaret(next.caret);
    window.requestAnimationFrame(() => {
      inputRef.current?.focus();
      inputRef.current?.setSelectionRange(next.caret, next.caret);
    });
  }

  return <>
    <div className="composer-input-shell composer-field">
      <div className="composer-input">
        {open && <FolderMentionMenu id={id} folders={options} activeIndex={selected} onHover={setIndex} onChoose={choose}
          className={popover ? "popover-mention-menu" : undefined} />}
        <textarea ref={inputRef} rows={1} value={value} aria-label={label}
          placeholder={onStop && !onQueue && !onSteer ? "Draft for Next Message" : label}
          aria-autocomplete="list" aria-expanded={open} aria-controls={open ? id : undefined}
          aria-activedescendant={open ? `${id}-${selected}` : undefined}
          onChange={event => { onChange(event.target.value); setCaret(event.target.selectionStart); }}
          onSelect={event => setCaret(event.currentTarget.selectionStart)} onBlur={() => setDismissed(key)} onPaste={onPaste}
          onKeyDown={event => {
            if (event.nativeEvent.isComposing || event.keyCode === 229) return;
            if (open && event.key === "Escape") {
              event.preventDefault();
              event.stopPropagation();
              setDismissed(key);
              return;
            }
            if (event.shiftKey || event.altKey) return;
            const modified = event.metaKey || event.ctrlKey;
            if (open && !modified) {
              if (event.key === "ArrowUp" || event.key === "ArrowDown") {
                event.preventDefault();
                moveComposerOption(id, selected, options.length, event.key, setIndex);
                return;
              }
              if (event.key === "Enter" || event.key === "Tab") {
                event.preventDefault();
                choose(options[selected]!);
                return;
              }
            }
            if (!modified && event.key === "ArrowUp" && value === "" && onEditQueued && !disabled) {
              event.preventDefault();
              onEditQueued();
              return;
            }
            if (event.key !== "Enter") return;
            event.preventDefault();
            if (disabled || !hasText) return;
            const deliver = onStop ? modified ? onQueue : onSteer ?? onQueue : onSend;
            deliver?.();
          }} />
      </div>
      {onStop ? <button type="button" className="send-button composer-action stop-send-button composer-stop"
        aria-label={stopLabel} title={`${stopLabel} (${stopKey})`} disabled={stopping} onClick={() => run(onStop)}>
        <Square aria-hidden="true" size={13} />
      </button> : <button type="button" className="send-button composer-action primary" aria-label="Send Message"
        title="Send Message (Return)" disabled={disabled || !hasText} onClick={() => run(onSend)}><ArrowUp aria-hidden="true" size={15} /></button>}
    </div>
    {onStop && hasText && (onQueue || onSteer) ? <div className="chat-delivery-actions" role="group" aria-label="Send During Turn">
      {onSteer && <button type="button" aria-label="Steer Message" aria-keyshortcuts="Enter" disabled={disabled} onClick={() => run(onSteer)} title="Send to the running turn">Steer <kbd>↩</kbd></button>}
      {onQueue && <button type="button" aria-label="Queue Message" aria-keyshortcuts={`${onSteer ? "" : "Enter "}${platform === "darwin" ? "Meta" : "Control"}+Enter`} disabled={disabled} onClick={() => run(onQueue)} title="Send after this turn">Queue <kbd>{onSteer ? queueKey : "↩"}</kbd></button>}
    </div> : onStop && hasText && !onSteer && !onQueue ? <p className="chat-draft-status">Send this draft after the current work finishes.</p> : null}
  </>;
}
