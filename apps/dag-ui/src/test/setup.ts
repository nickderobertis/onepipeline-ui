import "@testing-library/jest-dom/vitest";

// jsdom has no layout-backed scrolling. Timeline v2 deliberately calls this browser
// boundary; keep component tests at that boundary instead of replacing the hook.
Element.prototype.scrollIntoView ??= () => undefined;
// The same boundary for an element scrolled to an offset: `@oneharness/ui`'s focus
// placement, and this app's own for a missing turn's note, scroll the drawer this
// way. With no layout there is no distance to cover, so it only moves `scrollTop`.
Element.prototype.scrollTo ??= function scrollTo(
  this: Element,
  options?: ScrollToOptions | number,
) {
  if (typeof options === "object" && options.top !== undefined)
    this.scrollTop = options.top;
};

// The views render every stamp in the reader's own zone, so the assertions on those
// words only mean something against a fixed one. Set before any test file — and so
// before any `Date` — is read.
process.env.TZ = "UTC";

class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}

Object.defineProperty(globalThis, "ResizeObserver", {
  configurable: true,
  value: ResizeObserverStub,
});

Object.defineProperty(globalThis, "DOMMatrixReadOnly", {
  configurable: true,
  value: class {
    m22 = 1;
  },
});

// jsdom has no media queries: a width or a motion preference matches nothing here, as
// a wide screen with no preference does.
window.matchMedia ??= (query: string) =>
  ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  }) as unknown as MediaQueryList;

// Node's own global shadows jsdom's storage under this runner, leaving the window none:
// an in-memory store with the `Storage` interface stands in for each.
function memoryStorage(): Storage {
  const held = new Map<string, string>();
  return {
    get length() {
      return held.size;
    },
    key: (index: number) => [...held.keys()][index] ?? null,
    getItem: (key: string) => held.get(key) ?? null,
    setItem: (key: string, value: string) => void held.set(key, value),
    removeItem: (key: string) => void held.delete(key),
    clear: () => held.clear(),
  };
}
for (const name of ["localStorage", "sessionStorage"] as const) {
  if (window[name] === undefined)
    Object.defineProperty(window, name, {
      configurable: true,
      value: memoryStorage(),
    });
}
