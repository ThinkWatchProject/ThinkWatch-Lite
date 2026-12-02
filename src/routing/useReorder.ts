import { useEffect, useId, useRef, useState, type KeyboardEvent, type MouseEvent, type PointerEvent } from "react";
import { move } from "./model";
import { startRowDragPreview } from "./rowDragPreview";

const ROW_DRAG_THRESHOLD = 6;
const ROW_CONTROLS = [
  "button", "input", "select", "textarea", "a[href]", "summary",
  "[role=button]", "[role=checkbox]", "[role=switch]", "[role=combobox]", "[role=spinbutton]",
  "[contenteditable]:not([contenteditable=false])", "[data-no-reorder]",
].join(",");

interface DragGesture {
  pointerId: number;
  x: number;
  y: number;
  index: number;
  active: boolean;
}

/**
 * 在列表或表格的行上展开 `row(i, count)`。Tauri 接管了 HTML5 文件拖放，
 * 这里用指针事件，保留行的单击和行内控件。每个实例只排自己的行。
 */
export function useReorder(onMove: (from: number, to: number) => void, { bounded = false } = {}) {
  const scope = useId();
  const gesture = useRef<DragGesture | null>(null);
  const suppressClick = useRef(false);
  const preview = useRef<ReturnType<typeof startRowDragPreview>>(null);
  const [dragging, setDragging] = useState<number | null>(null);
  /** 放下时会落到哪个位置之前（等于长度时是末尾） */
  const [target, setTarget] = useState<number | null>(null);

  useEffect(() => {
    function reset() {
      if (!gesture.current) return;
      preview.current?.dispose();
      preview.current = null;
      gesture.current = null;
      setDragging(null);
      setTarget(null);
    }
    function cancelUncaptured(e: globalThis.PointerEvent) {
      if (gesture.current?.pointerId === e.pointerId) reset();
    }

    window.addEventListener("blur", reset);
    // A refresh can replace the pointer's target mid-drag. If the row handler
    // never receives the release, clean up the preview at the window boundary.
    window.addEventListener("pointerup", cancelUncaptured);
    window.addEventListener("pointercancel", cancelUncaptured);
    return () => {
      window.removeEventListener("blur", reset);
      window.removeEventListener("pointerup", cancelUncaptured);
      window.removeEventListener("pointercancel", cancelUncaptured);
      preview.current?.dispose();
    };
  }, []);

  function clear() {
    preview.current?.finish();
    preview.current = null;
    gesture.current = null;
    setDragging(null);
    setTarget(null);
  }

  function activate(e: PointerEvent<HTMLElement>, drag: DragGesture) {
    const rowSelector = `[data-reorder-row][data-reorder-scope="${CSS.escape(scope)}"]`;
    preview.current = startRowDragPreview(e.currentTarget, rowSelector, drag.index, drag.y, setTarget, bounded);
    if (!preview.current) return;
    e.preventDefault();
    drag.active = true;
    setDragging(drag.index);
  }

  function cancel(e: PointerEvent<HTMLElement>) {
    if (gesture.current?.pointerId === e.pointerId) clear();
  }

  function row(i: number, count: number, onKeyDown?: (e: KeyboardEvent<HTMLElement>) => void) {
    if (count < 2) return undefined;
    return {
      "data-reorder-row": i,
      "data-reorder-scope": scope,
      "aria-keyshortcuts": "Alt+ArrowUp Alt+ArrowDown",
      tabIndex: 0,
      onKeyDown: (e: KeyboardEvent<HTMLElement>) => {
        const step = reorderStep(e);
        if (!step) return onKeyDown?.(e);
        e.preventDefault();
        const to = i + step;
        if (to < 0 || to >= count) return;
        const row = e.currentTarget;
        onMove(i, to);
        requestAnimationFrame(() => restoreRowFocus(row));
      },
      onPointerDown: (e: PointerEvent<HTMLElement>) => {
        if (e.button !== 0 || !e.isPrimary || gesture.current) return;
        suppressClick.current = false;
        const target = e.target instanceof Element ? e.target : e.currentTarget;
        if (
          e.pointerType === "touch" ||
          !e.currentTarget.contains(target) ||
          target.closest(ROW_CONTROLS)
        ) return;

        const drag = { pointerId: e.pointerId, index: i, x: e.clientX, y: e.clientY, active: false };
        gesture.current = drag;
        try {
          // Preserve the original hit target for clicks that never become drags.
          target.setPointerCapture(e.pointerId);
        } catch {
          // A pointer canceled by the system may no longer be capturable.
        }
      },
      onDragStart: (e: MouseEvent<HTMLElement>) => {
        if (gesture.current) e.preventDefault();
      },
      onPointerMove: (e: PointerEvent<HTMLElement>) => {
        const drag = gesture.current;
        if (!drag || drag.pointerId !== e.pointerId) return;
        if (!drag.active) {
          if (Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < ROW_DRAG_THRESHOLD) return;
          activate(e, drag);
        }
        preview.current?.move(e.clientX, e.clientY);
      },
      onPointerUp: (e: PointerEvent<HTMLElement>) => {
        const drag = gesture.current;
        if (!drag || drag.pointerId !== e.pointerId) return;
        if (!drag.active) {
          gesture.current = null;
          return;
        }
        const to = preview.current?.move(e.clientX, e.clientY);
        suppressClick.current = true;
        clear();
        if (to == null) return;
        // 往后挪时，拿走自己之后下标要减一。
        const dest = to > drag.index ? to - 1 : to;
        if (dest !== drag.index) onMove(drag.index, dest);
      },
      onPointerCancel: cancel,
      onLostPointerCapture: cancel,
      onClickCapture: (e: MouseEvent<HTMLElement>) => {
        if (!suppressClick.current || e.detail === 0) return;
        suppressClick.current = false;
        e.preventDefault();
        e.stopPropagation();
      },
    };
  }

  /** 这一行要不要画插入线：`before` 画在它上沿，`after` 画在它下沿（只有最后一行用） */
  function marker(i: number, count: number): "before" | "after" | null {
    if (dragging == null || target == null) return null;
    if (target === dragging || target === dragging + 1) return null;
    if (target === i) return "before";
    if (i === count - 1 && target === count) return "after";
    return null;
  }

  return { row, state: (i: number, count: number) => ({ dragging: dragging === i, mark: marker(i, count) }), dragging };
}

/** 能排序的表里的一行：第几个、共几个，整行拖动，上移下移 */
export interface RowSort {
  index: number;
  count: number;
  row: ReturnType<ReturnType<typeof useReorder>["row"]>;
  mark: "before" | "after" | null;
  dragging: boolean;
  move: (d: -1 | 1) => void;
}

/**
 * 一张能排序的表：整行拖动、行菜单的上移下移、在行上按 Alt+↑/↓。`onReorder` 没给就不能排。
 *
 * **拖动中画的是开始拖动时的列表。**这一页跟着请求刷新，拖到一半来了新数据（新装了
 * 一个、有一个不见了）的话，行的进出场动画会把行挤来挤去，放下时的下标也对不上；放下
 * 之后才换成新的。
 *
 * 用键盘挪的那一行重新排过之后可能丢了焦点（React 挪的是它所在的那个节点）：焦点丢了
 * 就还给它
 */
export function useSortable<T>(
  items: T[],
  idOf: (item: T) => string,
  onReorder: ((ids: string[]) => void) | undefined,
) {
  const table = useRef<HTMLTableElement>(null);
  const [frozen, setFrozen] = useState<T[] | null>(null);
  const latest = useRef<string[]>([]);
  const commit = (ids: string[], focus?: string) => {
    onReorder?.(ids);
    if (focus === undefined) return;
    requestAnimationFrame(() => restoreRowFocus(table.current?.querySelector<HTMLElement>(`tr[data-row="${CSS.escape(focus)}"]`)));
  };
  const reorder = useReorder((from, to) => commit(move(latest.current, from, to)));
  const dragging = reorder.dragging !== null;
  if (dragging && frozen === null) setFrozen(items);
  else if (!dragging && frozen !== null) setFrozen(null);
  const list = (dragging ? frozen : null) ?? items;
  const ids = list.map(idOf);
  latest.current = ids;
  const sortOf = (id: string): RowSort | undefined => {
    if (!onReorder) return undefined;
    const i = ids.indexOf(id);
    // 正在淡出的那一行已经不在列表里：不能再拖、再挪
    if (i < 0) return undefined;
    return {
      index: i,
      count: ids.length,
      row: reorder.row(i, ids.length),
      ...reorder.state(i, ids.length),
      move: (d) => {
        const j = i + d;
        if (j < 0 || j >= ids.length) return;
        commit(move(ids, i, j), id);
      },
    };
  };
  return { list, table, sortOf };
}

/** 拖动中：被拖的那一行淡下去，放下的位置画一条线（和路由规则一样） */
export const sortRow = (sort: Pick<RowSort, "dragging" | "mark"> | undefined) =>
  sort && [
    "motion-reorder-row",
    sort.dragging && "opacity-50",
    sort.mark === "before" && "shadow-[inset_0_2px_0_var(--color-foreground)]",
    sort.mark === "after" && "shadow-[inset_0_-2px_0_var(--color-foreground)]",
  ];

/** 行上的按键：Alt+↑/↓ 上移下移，其余照 `openable` */
export function sortKeys<T extends Element>(sort: RowSort | undefined, onKeyDown: (e: KeyboardEvent<T>) => void) {
  return (e: KeyboardEvent<T>) => {
    const step = reorderStep(e);
    if (sort && step) {
      e.preventDefault();
      sort.move(step);
      return;
    }
    onKeyDown(e);
  };
}

function reorderStep(e: KeyboardEvent) {
  if (e.target !== e.currentTarget || !e.altKey) return 0;
  if (e.key === "ArrowUp") return -1;
  return e.key === "ArrowDown" ? 1 : 0;
}

function restoreRowFocus(row: HTMLElement | null | undefined) {
  const focused = document.activeElement;
  if (row?.isConnected && (!focused?.isConnected || focused === document.body)) row.focus();
}
