import type { TestContext } from "node:test";

/** Supply the layout that jsdom lacks. Rows stack in DOM order; spacers take
 * their rendered heights, and the viewport clamps scrollTop like the browser. */
export function measureTranscript(t: TestContext, viewport: HTMLElement) {
  const heights = new WeakMap<Element, number>();
  const observers = new Map<Element, Set<() => void>>();
  class Resize {
    constructor(private readonly notify: () => void) {}
    observe(element: Element) {
      if (!observers.has(element)) observers.set(element, new Set());
      observers.get(element)!.add(this.notify);
    }
    disconnect() { for (const callbacks of observers.values()) callbacks.delete(this.notify); }
  }
  const original = Object.getOwnPropertyDescriptor(globalThis, "ResizeObserver");
  Object.defineProperty(globalThis, "ResizeObserver", { configurable: true, value: Resize });
  t.after(() => {
    if (original) Object.defineProperty(globalThis, "ResizeObserver", original);
    else Reflect.deleteProperty(globalThis, "ResizeObserver");
  });

  function height(element: Element): number {
    if (heights.has(element)) return heights.get(element)!;
    if (element.hasAttribute("data-chat-message")) return 96;
    if (element.matches("button")) return 32;
    const spacer = (element as HTMLElement).style.height;
    if (spacer) return parseFloat(spacer);
    return Array.from(element.children).reduce((total, child) => total + height(child), 0);
  }
  let top = 0;
  const maxScroll = () => Math.max(0, height(viewport) - 590);
  Object.defineProperties(viewport, {
    clientHeight: { value: 590 },
    scrollHeight: { get: () => Math.max(590, height(viewport)) },
    scrollTop: { get: () => Math.min(top, maxScroll()), set: (value: number) => { top = Math.min(maxScroll(), Math.max(0, value)); } },
  });
  const rect = HTMLElement.prototype.getBoundingClientRect;
  t.mock.method(HTMLElement.prototype, "getBoundingClientRect", function (this: HTMLElement) {
    if (!viewport.contains(this) || this === viewport) return rect.call(this);
    let y = -viewport.scrollTop;
    for (let node: Element = this; node !== viewport; node = node.parentElement!) {
      for (let sibling = node.previousElementSibling; sibling; sibling = sibling.previousElementSibling) y += height(sibling);
    }
    return { top: y, bottom: y + height(this), height: height(this) } as DOMRect;
  });
  return (element: HTMLElement, newHeight: number) => {
    heights.set(element, newHeight);
    for (const notify of [...observers.get(element) ?? []]) notify();
  };
}
