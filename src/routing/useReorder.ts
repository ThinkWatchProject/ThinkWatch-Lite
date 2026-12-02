import { useEffect, useId, useRef, useState, type KeyboardEvent, type MouseEvent, type PointerEvent } from "react";
import { move } from "./model";
import { startRowDragPreview } from "./rowDragPreview";

const ROW_DRAG_THRESHOLD = 6;
const ROW_CONTROLS = [
  "button", "input", "select", "textarea", "a[href]", "summary",
  "[role=button]", "[role=checkbox]", "[role=switch]", "[role=combobox]",
  "[contenteditable=true]", "[data-no-reorder]",
].join(",");

interface DragGesture {
  pointerId: number;
  x: number;
  y: number;
  index: number;
  active: boolean;
}

/**
 * 拖动把手调整一张列表的顺序。
 *
 * **用指针事件，不用 HTML5 拖放。**Tauri 的窗口默认接管拖放（为了接住从
 * Finder 拖进来的文件），网页里的 `dragstart` / `drop` 因此时有时无；指针
 * 事件不受它影响。行上标 `data-reorder-row={i}`，把手上摊 `handle(i)`。
 *
 * `scope`：一页上有好几张能各自排序的表时，各给一个名字，行上再标
 * `data-reorder-scope={scope}`。只认同一张表里的行：拖到别的表上等于没放下。
 */
export function useReorder(onMove: (from: number, to: number) => void, scope?: string, wholeRow = false) {
  const rowSelector = () => scope === undefined
    ? "[data-reorder-row]"
    : `[data-reorder-row][data-reorder-scope="${CSS.escape(scope)}"]`;
  const gesture = useRef<DragGesture | null>(null);
  const suppressClick = useRef(false);
  const preview = useRef<ReturnType<typeof startRowDragPreview>>(null);
  const [dragging, setDragging] = useState<number | null>(null);
  /** 放下时会落到哪个位置之前（等于长度时是末尾） */
  const [target, setTarget] = useState<number | null>(null);

  useEffect(() => () => preview.current?.dispose(), []);

  function locate(e: PointerEvent): number | null {
    if (preview.current) return preview.current.move(e.clientX, e.clientY);
    const el = document.elementFromPoint(e.clientX, e.clientY)?.closest<HTMLElement>(rowSelector());
    if (!el) return null;
    const i = Number(el.dataset.reorderRow);
    const r = el.getBoundingClientRect();
    return e.clientY < r.top + r.height / 2 ? i : i + 1;
  }

  function clear() {
    preview.current?.finish();
    preview.current = null;
    gesture.current = null;
    setDragging(null);
    setTarget(null);
  }

  function activate(e: PointerEvent<HTMLElement>, drag: DragGesture, index: number) {
    e.preventDefault();
    drag.active = true;
    drag.index = index;
    if (wholeRow) preview.current = startRowDragPreview(e.currentTarget, rowSelector(), index, drag.y, setTarget);
    setDragging(index);
  }

  function cancel(e: PointerEvent<HTMLElement>) {
    if (gesture.current?.pointerId === e.pointerId) clear();
  }

  function handle(i: number) {
    return {
      onPointerDown: (e: PointerEvent<HTMLElement>) => {
        if (e.button !== 0 || !e.isPrimary || gesture.current) return;
        suppressClick.current = false;
        const target = e.target instanceof Element ? e.target : e.currentTarget;
        if (wholeRow && (
          e.pointerType === "touch" ||
          !e.currentTarget.contains(target) ||
          target.closest(ROW_CONTROLS)
        )) return;

        const drag = { pointerId: e.pointerId, index: i, x: e.clientX, y: e.clientY, active: false };
        gesture.current = drag;
        try {
          // Preserve the original hit target for clicks that never become drags.
          (wholeRow ? target : e.currentTarget).setPointerCapture(e.pointerId);
        } catch {
          // A pointer canceled by the system may no longer be capturable.
        }
        if (!wholeRow) activate(e, drag, i);
      },
      onPointerMove: (e: PointerEvent<HTMLElement>) => {
        const drag = gesture.current;
        if (!drag || drag.pointerId !== e.pointerId) return;
        if (!drag.active) {
          if (Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < ROW_DRAG_THRESHOLD) return;
          activate(e, drag, i);
        }
        setTarget(locate(e));
      },
      onPointerUp: (e: PointerEvent<HTMLElement>) => {
        const drag = gesture.current;
        if (!drag || drag.pointerId !== e.pointerId) return;
        if (!drag.active) {
          gesture.current = null;
          return;
        }
        const to = locate(e);
        suppressClick.current = wholeRow;
        clear();
        if (to === null) return;
        // 往后挪时，拿走自己之后下标要减一。
        const dest = to > drag.index ? to - 1 : to;
        if (dest !== drag.index) onMove(drag.index, dest);
      },
      onPointerCancel: cancel,
      onLostPointerCapture: cancel,
      onClickCapture: wholeRow ? (e: MouseEvent<HTMLElement>) => {
        if (!suppressClick.current || e.detail === 0) return;
        suppressClick.current = false;
        e.preventDefault();
        e.stopPropagation();
      } : undefined,
      style: wholeRow ? undefined : { cursor: dragging === i ? "grabbing" : "grab", touchAction: "none" as const },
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

  return { handle, dragging, marker };
}

/** 能排序的表里的一行：第几个、共几个，拖动把手，上移下移 */
export interface RowSort {
  index: number;
  count: number;
  /** 行上标的：`useReorder` 按它认是哪一行、是不是这一张表的 */
  attrs: { "data-reorder-row": number; "data-reorder-scope": string };
  handle: ReturnType<ReturnType<typeof useReorder>["handle"]>;
  mark: "before" | "after" | null;
  dragging: boolean;
  move: (d: -1 | 1) => void;
}

/**
 * 一张能排序的表：拖动把手、行菜单的上移下移、在行上按 Alt+↑/↓。`onReorder` 没给就不能排。
 *
 * **拖动中画的是按下把手那一刻的列表。**这一页跟着请求刷新，拖到一半来了新数据（新装了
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
  { wholeRow = false }: { wholeRow?: boolean } = {},
) {
  const scope = useId();
  const table = useRef<HTMLTableElement>(null);
  const [frozen, setFrozen] = useState<T[] | null>(null);
  const latest = useRef<string[]>([]);
  const commit = (ids: string[], focus?: string) => {
    onReorder?.(ids);
    if (focus === undefined) return;
    requestAnimationFrame(() => {
      const a = document.activeElement;
      if (a && a !== document.body && a.isConnected) return;
      table.current?.querySelector<HTMLElement>(`tr[data-row="${CSS.escape(focus)}"]`)?.focus();
    });
  };
  const reorder = useReorder((from, to) => commit(move(latest.current, from, to)), scope, wholeRow);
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
      attrs: { "data-reorder-row": i, "data-reorder-scope": scope },
      handle: reorder.handle(i),
      mark: reorder.marker(i, ids.length),
      dragging: reorder.dragging === i,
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
export const sortRow = (sort: RowSort | undefined) =>
  sort && [
    sort.dragging && "opacity-50",
    sort.mark === "before" && "shadow-[inset_0_2px_0_var(--color-foreground)]",
    sort.mark === "after" && "shadow-[inset_0_-2px_0_var(--color-foreground)]",
  ];

/** 行上的按键：Alt+↑/↓ 上移下移，其余照 `openable` */
export function sortKeys<T extends Element>(sort: RowSort | undefined, onKeyDown: (e: KeyboardEvent<T>) => void) {
  return (e: KeyboardEvent<T>) => {
    if (sort && e.target === e.currentTarget && e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
      e.preventDefault();
      sort.move(e.key === "ArrowUp" ? -1 : 1);
      return;
    }
    onKeyDown(e);
  };
}
