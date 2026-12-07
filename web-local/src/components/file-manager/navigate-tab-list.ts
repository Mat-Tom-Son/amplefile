import type { KeyboardEvent } from "react";

/** Move focus and activate the next tab in visual order. Modified keys belong to the window. */
export function navigateTabList(event: KeyboardEvent<HTMLElement>) {
  if (event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
  const tabs = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('[role="tab"]'));
  const index = tabs.indexOf(event.target as HTMLButtonElement);
  if (index < 0) return;
  let next: number;
  switch (event.key) {
    case "Home": next = 0; break;
    case "End": next = tabs.length - 1; break;
    case "ArrowRight": next = (index + 1) % tabs.length; break;
    case "ArrowLeft": next = (index + tabs.length - 1) % tabs.length; break;
    default: return;
  }
  event.preventDefault();
  tabs[next]!.focus();
  tabs[next]!.click();
}
