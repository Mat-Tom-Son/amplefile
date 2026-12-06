/**
 * Keep the front tab in view as the strip changes size or order. Its frame
 * slides between selections unless the app or system requests reduced motion.
 */
export function createTabChromeMotion(strip: HTMLElement, chrome: HTMLElement) {
  const view = strip.ownerDocument.defaultView!;
  const root = strip.ownerDocument.documentElement;
  const systemMotion = typeof view.matchMedia === "function" ? view.matchMedia("(prefers-reduced-motion: reduce)") : null;
  let front: HTMLElement | null = null;
  let selected: HTMLElement | null = null;
  let geometry: { left: number; top: number; width: number; height: number } | null = null;
  let animation: Animation | null = null;

  function reduceMotion(): boolean {
    const preference = root.dataset.appearanceMotion;
    return preference === "reduce" || Boolean(systemMotion?.matches);
  }

  function settle(): void {
    animation?.cancel();
    animation = null;
  }

  function position(animate: boolean): void {
    if (!selected?.isConnected || !strip.contains(selected)) {
      settle();
      geometry = null;
      chrome.style.visibility = "hidden";
      delete strip.dataset.activeChrome;
      return;
    }
    const stripBox = strip.getBoundingClientRect();
    const tabBox = selected.getBoundingClientRect();
    const next = {
      left: tabBox.left - stripBox.left + strip.scrollLeft,
      top: tabBox.top - stripBox.top + strip.scrollTop,
      width: tabBox.width,
      height: tabBox.height,
    };
    if (geometry && Object.entries(next).every(([key, value]) => Math.abs(value - geometry![key as keyof typeof next]) < 0.1)) return;
    // Read the interpolated position before cancelling, so quick clicks retarget
    // from the visible shape instead of snapping back to the previous tab.
    const previous = geometry ? chrome.getBoundingClientRect() : null;
    settle();
    Object.assign(chrome.style, {
      left: `${next.left}px`, top: `${next.top}px`,
      width: `${next.width}px`, height: `${next.height}px`, visibility: "visible",
    });
    strip.dataset.activeChrome = "ready";
    geometry = next;
    if (!animate || !previous || reduceMotion() || typeof chrome.animate !== "function") return;
    animation = chrome.animate([
      { transform: `translateX(${previous.left - tabBox.left}px)`, width: `${previous.width}px` },
      { transform: "translateX(0px)", width: `${next.width}px` },
    ], { duration: 180, easing: "cubic-bezier(.2,0,0,1)" });
  }

  function layout(animate = false): void {
    position(animate);
    settleTabStrip(strip, front);
  }

  // A neighbour can move the frame without resizing the selected tab. Observe
  // every tab, including the in-flow copies that shrink away on close.
  const resize = typeof view.ResizeObserver === "function" ? new view.ResizeObserver(() => layout()) : null;
  resize?.observe(strip);
  for (const child of strip.children) if (child !== chrome) resize?.observe(child);
  const children = new view.MutationObserver(records => {
    for (const record of records) {
      for (const node of record.removedNodes) if (node instanceof view.HTMLElement) resize?.unobserve(node);
      for (const node of record.addedNodes) if (node instanceof view.HTMLElement) resize?.observe(node);
    }
    layout();
  });
  children.observe(strip, { childList: true });
  const scrolled = () => settleTabStrip(strip, null);
  strip.addEventListener("scroll", scrolled, { passive: true });

  const preferenceObserver = new view.MutationObserver(() => { if (reduceMotion()) settle(); });
  preferenceObserver.observe(root, { attributes: true, attributeFilter: ["data-appearance-motion"] });
  const onSystemMotionChange = () => { if (reduceMotion()) settle(); };
  systemMotion?.addEventListener("change", onSystemMotionChange);
  return {
    select(tab: HTMLElement | null, showFrame: boolean): void {
      const next = showFrame ? tab : null;
      const animate = Boolean(selected && next && selected !== next);
      front = tab;
      selected = next;
      layout(animate);
    },
    dispose(): void {
      settle();
      strip.removeEventListener("scroll", scrolled);
      children.disconnect();
      resize?.disconnect();
      preferenceObserver.disconnect();
      systemMotion?.removeEventListener("change", onSystemMotionChange);
    },
  };
}

/**
 * With more tabs than fit, the strip scrolls. This keeps the tab in front
 * inside the strip and marks which edges hold more tabs (`data-more`: none,
 * start, end, or both), which the stylesheet fades.
 */
function settleTabStrip(strip: HTMLElement, front: HTMLElement | null): void {
  if (front) {
    const box = strip.getBoundingClientRect();
    const tab = front.getBoundingClientRect();
    if (tab.left < box.left) strip.scrollLeft -= box.left - tab.left + 12;
    else if (tab.right > box.right) strip.scrollLeft += tab.right - box.right + 12;
  }
  const more = strip.scrollWidth - strip.clientWidth;
  strip.dataset.more = more <= 1 ? "none" : strip.scrollLeft <= 1 ? "end" : strip.scrollLeft >= more - 1 ? "start" : "both";
}
