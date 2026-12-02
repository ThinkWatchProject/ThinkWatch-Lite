import { prefersReducedMotion } from "@/ui/motion";
import { startDragCursor } from "./rowDragCursor";

const SETTLE_ANIMATION = "tw-row-reorder";
const SCROLL_EDGE = 48;

function floatingRow(source: HTMLElement, bounds: DOMRect) {
  // Keep the drag preview in viewport coordinates outside scroll and modal clipping.
  const overlay = document.createElement("div");
  overlay.className = "row-reorder-overlay";
  overlay.setAttribute("aria-hidden", "true");
  overlay.inert = true;
  overlay.style.left = `${bounds.left}px`;
  overlay.style.width = `${bounds.width}px`;

  const copy = source.cloneNode(true) as HTMLElement;
  copy.removeAttribute("id");
  delete copy.dataset.reorderRow;
  delete copy.dataset.reorderScope;
  delete copy.dataset.row;
  copy.classList.remove("motion-row-in", "motion-row-out");
  for (const node of copy.querySelectorAll("[id]")) node.removeAttribute("id");
  const table = source.closest("table");
  if (table && source instanceof HTMLTableRowElement) {
    const shell = table.cloneNode(false) as HTMLTableElement;
    shell.removeAttribute("id");
    const columns = document.createElement("colgroup");
    shell.append(columns);
    for (const cell of source.cells) {
      const col = document.createElement("col");
      col.style.width = `${cell.getBoundingClientRect().width}px`;
      columns.append(col);
    }
    shell.createTBody().append(copy);
    overlay.append(shell);
  } else {
    overlay.append(copy);
  }
  document.body.append(overlay);
  return overlay;
}

function scrollParent(element: HTMLElement): Element | null {
  for (let parent = element.parentElement; parent; parent = parent.parentElement) {
    const scrollable = parent.scrollHeight > parent.clientHeight;
    if (scrollable && /^(auto|scroll)$/.test(getComputedStyle(parent).overflowY)) return parent;
  }
  const viewport = document.scrollingElement;
  return viewport && viewport.scrollHeight > viewport.clientHeight ? viewport : null;
}

export function startRowDragPreview(
  handle: HTMLElement,
  selector: string,
  start: number,
  pointerY: number,
  onTarget: (slot: number | null) => void,
  bounded: boolean,
) {
  const source = handle.closest<HTMLElement>(selector);
  const parent = source?.parentElement;
  if (!source || !parent) return null;
  const group = parent;
  const wrapper = source.closest("table")?.parentElement ?? group;
  const scroller = scrollParent(group);
  const rows = [...group.children].filter((row): row is HTMLElement =>
    row instanceof HTMLElement && row.matches(selector),
  );
  for (const row of rows) {
    for (const animation of row.getAnimations()) {
      if (animation.id === SETTLE_ANIMATION) animation.cancel();
    }
  }

  const initialTop = group.getBoundingClientRect().top;
  const sourceBounds = source.getBoundingClientRect();
  const { height } = sourceBounds;
  const gripOffset = pointerY - sourceBounds.top;
  // Hit testing stays on the unshifted layout as the neighbors move and the page scrolls.
  const slots = rows.map((row) => {
    const bounds = row.getBoundingClientRect();
    return {
      row,
      index: Number(row.dataset.reorderRow),
      bounds,
      midpoint: bounds.top - initialTop + bounds.height / 2,
    };
  });
  const before = slots[start - 1];
  const after = slots[start + 1];
  const moveDown = before ? sourceBounds.bottom - before.bounds.bottom : height;
  const moveUp = after ? after.bounds.top - sourceBounds.top : height;
  const overlay = floatingRow(source, sourceBounds);
  const cursor = startDragCursor();
  let overlayTop = sourceBounds.top;
  overlay.style.transform = `translateY(${overlayTop}px)`;
  for (const row of rows) row.dataset.reorderPreview = row === source ? "source" : "neighbor";

  let previous: number | null = null;
  let pointer: { x: number; y: number } | null = null;
  let scrollFrame: number | null = null;

  function insideColumn(x: number) {
    const bounds = wrapper.getBoundingClientRect();
    return x >= Math.max(0, bounds.left) && x <= Math.min(window.innerWidth, bounds.right);
  }

  function update(x: number, y: number) {
    const groupBounds = group.getBoundingClientRect();
    const localY = y - groupBounds.top;
    overlayTop = Math.max(0, Math.min(window.innerHeight - height, y - gripOffset));
    overlay.style.transform = `translateY(${overlayTop}px)`;

    // Blank space below the last row is the final drop slot, down to the window edge.
    const overRow = document.elementFromPoint(x, y)?.closest("[data-reorder-row]");
    const inside = insideColumn(x) && y >= 0 && y <= window.innerHeight && localY >= 0 &&
      (!bounded || y <= groupBounds.bottom) && (!overRow || overRow.matches(selector));
    const slot = inside ? (slots.find((item) => localY < item.midpoint)?.index ?? slots.length) : null;
    if (slot === previous) return slot;
    previous = slot;
    for (const { row, index } of slots) {
      if (row === source) continue;
      let offset = 0;
      if (slot !== null) {
        if (index > start && index < slot) offset = -moveUp;
        if (index < start && index >= slot) offset = moveDown;
      }
      row.style.setProperty("--reorder-y", `${offset}px`);
    }
    onTarget(slot);
    return slot;
  }

  function scroll() {
    scrollFrame = null;
    if (!pointer || !scroller || !group.isConnected || !insideColumn(pointer.x)) return;
    const isViewport = scroller === document.scrollingElement;
    const bounds = scroller.getBoundingClientRect();
    const top = isViewport ? 0 : Math.max(0, bounds.top);
    const bottom = isViewport ? window.innerHeight : Math.min(window.innerHeight, bounds.bottom);
    const { x, y } = pointer;
    if (y < top || y > bottom) return;
    const edge = Math.min(SCROLL_EDGE, (bottom - top) / 2);
    const upwards = Math.max(0, top + edge - y);
    const downwards = Math.max(0, y - bottom + edge);
    if (!upwards && !downwards) return;
    const before = scroller.scrollTop;
    const speed = Math.ceil(18 * (upwards || downwards) / edge);
    scroller.scrollTop += upwards ? -speed : speed;
    if (scroller.scrollTop === before) return;
    update(x, y);
    scrollFrame = requestAnimationFrame(scroll);
  }

  function move(x: number, y: number) {
    pointer = { x, y };
    const slot = update(x, y);
    if (scroller && scrollFrame === null) scrollFrame = requestAnimationFrame(scroll);
    return slot;
  }

  function clearRows() {
    if (scrollFrame !== null) cancelAnimationFrame(scrollFrame);
    overlay.remove();
    for (const row of rows) {
      delete row.dataset.reorderPreview;
      row.style.removeProperty("--reorder-y");
    }
  }

  function dispose() {
    clearRows();
    cursor?.dispose();
  }

  function finish() {
    const before = prefersReducedMotion() ? [] : rows.map((row) =>
      row === source ? overlayTop : row.getBoundingClientRect().top,
    );
    clearRows();
    cursor?.release();
    if (before.length === 0) return;
    requestAnimationFrame(() => {
      // React has committed the order. Ease from the position the user just saw.
      for (const [index, row] of rows.entries()) {
        if (!row.isConnected || row.dataset.reorderPreview) continue;
        const offset = before[index]! - row.getBoundingClientRect().top;
        if (Math.abs(offset) < 1) continue;
        const animation = row.animate(
          { translate: [`0 ${offset}px`, "0 0px"] },
          { duration: 160, easing: "ease-out" },
        );
        animation.id = SETTLE_ANIMATION;
      }
    });
  }

  return { move, finish, dispose };
}
