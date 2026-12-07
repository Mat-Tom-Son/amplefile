import { useLayoutEffect, useRef, useState, Fragment, type CSSProperties, type KeyboardEvent } from "react";
import { ChildDisclosure } from "../chat/ChildDisclosure";
import type { QuickMenuState } from "./file-manager-menus";

/** The renderer menu used wherever the host has no native menu. */
export function QuickMenu({ menu, onClose }: { menu: QuickMenuState; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [opened, setOpened] = useState(new Set<string>());
  useLayoutEffect(() => {
    const element = ref.current!;
    // Clamp the settled menu, independent of its entrance scale.
    const position = () => {
      const { offsetWidth: width, offsetHeight: height } = element;
      const left = Math.max(4, Math.min(menu.x, window.innerWidth - width - 4));
      const top = Math.max(4, Math.min(menu.y, window.innerHeight - height - 4));
      element.style.left = `${left}px`;
      element.style.top = `${top}px`;
      element.style.transformOrigin = `${Math.max(0, menu.x - left)}px ${Math.max(0, menu.y - top)}px`;
    };
    position();
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(position);
    observer?.observe(element);
    if (!element.contains(document.activeElement)) element.querySelector<HTMLButtonElement>('button:enabled')?.focus();
    return () => observer?.disconnect();
  }, [menu, opened]);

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
    const items = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('button:enabled')).filter(item => !item.closest("[inert]"));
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

  function renderItems(items: QuickMenuState["items"], depth = 0): React.ReactNode {
    return items.map((item, index) => {
      if (item.command === "-") return <div key={index} className="fm-menu-sep" role="separator" />;
      const choose = <button key={item.command} type="button" className="fm-menu-i" role={item.checked === undefined ? "menuitem" : "menuitemradio"} aria-checked={item.checked} disabled={item.disabled} tabIndex={-1} title={item.description} aria-label={item.description}
        onClick={() => { dismiss(); menu.run(item.command); }}>{item.content ?? item.label}</button>;
      if (!depth && !item.children?.length) return choose;
      const expanded = opened.has(item.command);
      return <Fragment key={item.command}><div className={`fm-menu-branch${depth ? " is-child" : ""}`} style={{ "--child-indent": `${Math.min(depth, 3) * 12}px` } as CSSProperties}>
        {!!item.children?.length && <ChildDisclosure title={item.label} open={expanded} onToggle={() => setOpened(previous => {
          const next = new Set(previous);
          if (expanded) next.delete(item.command); else next.add(item.command);
          return next;
        })} />}{choose}</div>
        {expanded && item.children && <div className="fm-menu-children" data-exit-motion="collapse" data-exit-key={item.command}>
          <div>{renderItems(item.children, depth + 1)}</div>
        </div>}
      </Fragment>;
    });
  }

  return <>
    <div className="fm-menu-back" onClick={dismiss} onContextMenu={event => { event.preventDefault(); dismiss(); }} />
    <div ref={ref} className="fm-menu" role="menu" onKeyDown={keyDown}>
      {renderItems(menu.items)}
    </div>
  </>;
}
