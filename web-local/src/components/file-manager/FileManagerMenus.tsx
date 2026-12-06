import { useLayoutEffect, useRef, type KeyboardEvent } from "react";
import type { QuickMenuState } from "./file-manager-menus";

/** The renderer menu used wherever the host has no native menu. */
export function QuickMenu({ menu, onClose }: { menu: QuickMenuState; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const element = ref.current!;
    // Clamp the settled menu, independent of its entrance scale.
    const { offsetWidth: width, offsetHeight: height } = element;
    const left = Math.max(4, Math.min(menu.x, window.innerWidth - width - 4));
    const top = Math.max(4, Math.min(menu.y, window.innerHeight - height - 4));
    element.style.left = `${left}px`;
    element.style.top = `${top}px`;
    element.style.transformOrigin = `${Math.max(0, menu.x - left)}px ${Math.max(0, menu.y - top)}px`;
    element.querySelector<HTMLButtonElement>('button:enabled')?.focus();
  }, [menu]);

  function dismiss() {
    onClose();
    const trigger = menu.trigger;
    (trigger.closest<HTMLElement>('[role="grid"]') ?? trigger).focus({ preventScroll: true });
  }

  function keyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (event.key === "Escape" || event.key === "Tab") {
      event.preventDefault();
      dismiss();
      return;
    }
    const items = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('button:enabled'));
    const index = items.indexOf(event.target as HTMLButtonElement);
    let next: number;
    switch (event.key) {
      case "ArrowDown": next = (index + 1) % items.length; break;
      case "ArrowUp": next = (index - 1 + items.length) % items.length; break;
      case "Home": next = 0; break;
      case "End": next = items.length - 1; break;
      default: return;
    }
    event.preventDefault();
    items[next]?.focus();
  }

  return <>
    <div className="fm-menu-back" onClick={dismiss} onContextMenu={event => { event.preventDefault(); dismiss(); }} />
    <div ref={ref} className="fm-menu" role="menu" onKeyDown={keyDown}>
      {menu.items.map((item, index) => item.command === "-"
        ? <div key={index} className="fm-menu-sep" role="separator" />
        : <button key={item.command} type="button" className="fm-menu-i" role={item.checked === undefined ? "menuitem" : "menuitemradio"} aria-checked={item.checked} disabled={item.disabled} tabIndex={-1}
            onClick={() => { dismiss(); menu.run(item.command); }}>{item.content ?? item.label}</button>)}
    </div>
  </>;
}
