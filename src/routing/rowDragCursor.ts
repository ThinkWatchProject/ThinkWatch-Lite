import { prefersReducedMotion } from "@/ui/motion";

const BEFORE_GRASP_MS = 70;
const AFTER_RELEASE_MS = 95;
const OPEN_HAND_ATTRIBUTE = "data-row-reorder-open-hand";

let disposeCurrent: (() => void) | undefined;

export function startDragCursor() {
  disposeCurrent?.();
  if (prefersReducedMotion()) return null;

  const body = document.body;
  const listeners = new AbortController();
  let timer: number | undefined;

  function showOpenHand(duration: number, onEnd: () => void) {
    window.clearTimeout(timer);
    body.setAttribute(OPEN_HAND_ATTRIBUTE, "");
    timer = window.setTimeout(onEnd, duration);
  }

  function dispose() {
    window.clearTimeout(timer);
    body.removeAttribute(OPEN_HAND_ATTRIBUTE);
    listeners.abort();
    if (disposeCurrent === dispose) disposeCurrent = undefined;
  }

  function release() {
    if (listeners.signal.aborted) return;
    window.addEventListener("pointerdown", dispose, { capture: true, signal: listeners.signal });
    showOpenHand(AFTER_RELEASE_MS, dispose);
  }

  disposeCurrent = dispose;
  window.addEventListener("blur", dispose, { signal: listeners.signal });
  // While the overlay is present, removing the override shows the native closed hand.
  showOpenHand(BEFORE_GRASP_MS, () => body.removeAttribute(OPEN_HAND_ATTRIBUTE));
  return { release, dispose };
}
