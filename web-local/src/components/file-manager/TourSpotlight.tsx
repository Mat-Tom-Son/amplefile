import { useLayoutEffect, useRef, type ReactNode } from "react";
import { type TourStep } from "./product-tour";
import { settleIn } from "../../lib/motion";

/** Steps without a target, the opening and the introduction, sit in the middle of the window. */
const targets: Partial<Record<TourStep, string>> = {
  folders: '[data-tour-target="folders"]',
  makeFolder: '[data-tour-target="documents"]',
  openFolder: '[data-fm-path][aria-selected="true"]',
  connectFolder: '[data-tour-target="connect-folder"]',
  storage: '[data-tour-target="folders"] button[aria-current="page"]',
  model: ".fm-comp .composer-panel-meta button",
  message: ".fm-comp .fm-field",
  chats: ".fm-chats",
  history: '[data-tour-target="history"]',
  browser: '[data-tour-target="browser"]',
  settings: '[data-tour-target="settings"]',
};
const focusable = 'button:not(:disabled), input:not(:disabled), select:not(:disabled), a[href], summary';
const clamp = (n: number, low: number, high: number) => Math.max(low, Math.min(high, n));

/** Position the card on a side with room; pin the arrow independently when
 * the card has to slide away from the edge of the window. */
export function tourPlacement(target: DOMRect | null, width: number, naturalHeight: number, vw: number, vh: number) {
  const margin = 12, gap = 16, arrowInset = 16;
  let maxHeight = vh - 2 * margin;
  let height = Math.min(naturalHeight, maxHeight);
  let x = (vw - width) / 2, y = (vh - height) / 2;
  let side = "center", arrow = 0;
  if (target) {
    const cx = target.left + target.width / 2, cy = target.top + target.height / 2;
    const room = [
      { side: "right", space: vw - target.right - width }, { side: "left", space: target.left - width },
      { side: "bottom", space: vh - target.bottom - height }, { side: "top", space: target.top - height },
    ];
    // Near a window edge the card can fit beside the control while the arrow
    // would hit a rounded corner. Prefer the other axis in that case.
    const fits = room.filter(option => option.space >= gap + margin);
    const fit = fits.find(({ side }) => side === "right" || side === "left"
      ? cy >= margin + arrowInset && cy <= vh - margin - arrowInset
      : cx >= margin + arrowInset && cx <= vw - margin - arrowInset) ?? fits[0];
    if (fit) side = fit.side;
    else {
      // The tall AI setup card scrolls above or below its model button.
      side = target.top > vh - target.bottom ? "top" : "bottom";
      const available = (side === "top" ? target.top : vh - target.bottom) - gap - margin;
      if (available > 72) {
        maxHeight = available;
        height = Math.min(height, maxHeight);
      } else {
        side = room.reduce((a, b) => a.space >= b.space ? a : b).side;
      }
    }
    const beside = side === "left" || side === "right";
    x = side === "right" ? target.right + gap : side === "left" ? target.left - gap - width : cx - width / 2;
    y = side === "bottom" ? target.bottom + gap : side === "top" ? target.top - gap - height : cy - height / 2;
    x = clamp(x, margin, vw - width - margin);
    y = clamp(y, margin, vh - height - margin);
    arrow = beside ? clamp(cy - y, arrowInset, height - arrowInset) : clamp(cx - x, arrowInset, width - arrowInset);
  }
  return { x, y, side, arrow, height };
}

export function TourSpotlight({ step, live, children, onClose }: {
  step: TourStep; live: boolean; children: ReactNode; onClose: () => void;
}) {
  const overlay = useRef<HTMLDivElement>(null);
  const card = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  useLayoutEffect(() => {
    const previous = document.activeElement;
    return () => { if (previous instanceof HTMLElement && previous.isConnected) previous.focus({ preventScroll: true }); };
  }, []);
  useLayoutEffect(() => {
    const layer = overlay.current!, panel = card.current!;
    const shell = layer.parentElement!;
    const findTarget = () => { const selector = targets[step]; return selector ? shell.querySelector<HTMLElement>(selector) : null; };
    panel.querySelector(".fm-tour-scroll")?.scrollTo?.(0, 0);
    panel.focus({ preventScroll: true });
    let target: HTMLElement | null = null;
    let frame = 0;
    const sizes = typeof ResizeObserver !== "undefined" ? new ResizeObserver(schedule) : null;
    sizes?.observe(shell);
    sizes?.observe(panel);
    const content = panel.querySelector<HTMLElement>(".fm-tour-content:not([inert])")!;
    sizes?.observe(content);
    // Layout can shift without a resize (a sidebar row arrives, the panel
    // slides open, or a tab scrolls). Only write when geometry changes.
    let previous = "";
    function measure() {
      frame = 0;
      const next = findTarget();
      if (next !== target) {
        if (target) sizes?.unobserve(target);
        if (next) {
          sizes?.observe(next);
          next.scrollIntoView?.({ block: "nearest", inline: "nearest", behavior: "instant" });
          if (step === "openFolder") settleIn([next]);
        }
      }
      target = next;
      let rect = target?.getBoundingClientRect() ?? null;
      const scroll = target?.closest(".fm-sidebar-scroll")?.getBoundingClientRect();
      if (rect && scroll) {
        const top = Math.max(scroll.top, rect.top), bottom = Math.min(scroll.bottom, rect.bottom);
        rect = new window.DOMRect(rect.left, top, rect.width, Math.max(0, bottom - top));
      }
      const vh = window.innerHeight;
      const contentHeight = step === "model" ? Math.min(content.offsetHeight, vh / 2) : content.offsetHeight;
      const { x, y, side, arrow, height } = tourPlacement(rect, panel.offsetWidth, contentHeight, window.innerWidth, vh);
      const bounds = [rect ? rect.left - 3 : 0, rect ? rect.top - 3 : 0, rect ? rect.width + 6 : 0, rect ? rect.height + 6 : 0];
      const signature = [Boolean(rect), x, y, side, arrow, height, ...bounds].join(",");
      if (signature !== previous) {
        previous = signature;
        layer.dataset.side = side;
        layer.dataset.targetVisible = String(Boolean(rect && rect.width && rect.height));
        ["--spot-x", "--spot-y", "--spot-width", "--spot-height", "--card-x", "--card-y", "--arrow", "--card-height"].forEach((key, i) =>
          layer.style.setProperty(key, `${[...bounds, x, y, arrow, height][i]}px`));
        schedule();
      }
    }
    function schedule() {
      if (!frame) frame = window.requestAnimationFrame(measure);
    }
    const changes = new window.MutationObserver(schedule);
    changes.observe(shell, { childList: true, subtree: true, attributes: true, characterData: true });
    window.addEventListener("resize", schedule);
    document.addEventListener("scroll", schedule, true);
    shell.addEventListener("transitionstart", schedule);
    shell.addEventListener("animationstart", schedule);
    measure();
    const containFocus = () => {
      const focused = document.activeElement;
      const control = live ? findTarget() : null;
      if (focused instanceof HTMLElement && (panel.contains(focused) || control?.contains(focused) || control?.closest('[role="grid"]') === focused
        || focused.closest('[role="dialog"], [role="menu"]'))) return;
      panel.focus({ preventScroll: true });
    };
    const firstFrame = window.requestAnimationFrame(containFocus);
    document.addEventListener("focusin", containFocus);
    function keydown(event: KeyboardEvent) {
      const activeDialog = document.activeElement?.closest('[role="dialog"], [role="menu"]');
      if (activeDialog && activeDialog !== panel && !panel.contains(activeDialog)) return;
      if (event.key === "Escape") {
        if (content.querySelector('[aria-haspopup="listbox"][aria-expanded="true"]')) return;
        event.preventDefault(); event.stopImmediatePropagation(); close.current();
      }
      if (event.key !== "Tab") return;
      const stops = [...panel.querySelectorAll<HTMLElement>(focusable)].filter(el => !el.closest("[inert]") && el.checkVisibility?.() !== false);
      const control = live ? findTarget() : null;
      if (control) {
        const grid = control.closest<HTMLElement>('[role="grid"]');
        if (grid) stops.push(grid);
        else stops.push(...(control.matches(focusable) ? [control] : []), ...control.querySelectorAll<HTMLElement>(focusable));
      }
      const current = stops.indexOf(document.activeElement as HTMLElement);
      const index = event.shiftKey ? (current <= 0 ? stops.length - 1 : current - 1) : (current + 1) % stops.length;
      event.preventDefault();
      stops[index]?.focus();
    }
    window.addEventListener("keydown", keydown, true);
    return () => {
      document.removeEventListener("focusin", containFocus);
      changes.disconnect();
      sizes?.disconnect();
      window.removeEventListener("resize", schedule);
      document.removeEventListener("scroll", schedule, true);
      shell.removeEventListener("transitionstart", schedule);
      shell.removeEventListener("animationstart", schedule);
      window.cancelAnimationFrame(frame);
      window.cancelAnimationFrame(firstFrame);
      window.removeEventListener("keydown", keydown, true);
    };
  }, [step, live]);
  return <div className="fm-tour" ref={overlay} data-live={live} data-step={step} data-native-view-occluder="true">
    <div className="fm-tour-ring" aria-hidden="true"><div className="fm-tour-outline" key={step} /></div>
    <div className="fm-tour-shield" aria-hidden="true" />
    <div className="fm-tour-card" role="dialog" aria-labelledby="fm-tour-title" aria-describedby="fm-tour-body" tabIndex={-1} ref={card}>
      <div className="fm-tour-scroll"><div className="fm-tour-content" key={step} data-exit-motion="css" data-exit-key={step}>{children}</div></div>
    </div>
  </div>;
}
