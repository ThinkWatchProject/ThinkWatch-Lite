/**
 * 更新流程在界面这一侧的类型和纯函数。
 *
 * 更新窗口和设置页都用它们。**判断在 Rust 里**（这一份怎么装上来的、
 * 能不能自己装、该不该弹窗），这里只负责把 Rust 给的状态说成一句话。
 */
import { textOf, type Lang } from "@/i18n";
import { updateText } from "./Update.i18n";

/**
 * 这一份是怎么装上来的。决定更新由谁做。
 *
 * `portable` 是 Windows 的绿色版（解压即用的 zip）：和 `standalone` 一样在窗口里
 * 一键装好，换的是它自己文件夹里的文件。
 */
export type Install = "homebrew" | "standalone" | "portable" | "dev";

/** 查到的新版本。 */
export interface Found {
  version: string;
}

/** 设置页读的那份状态。 */
export interface UpdateView {
  version: string;
  install: Install;
  check_updates: boolean;
  offer: Found | null;
}

/** 更新窗口要画的东西。 */
export interface Offer extends Found {
  current: string;
  install: Install;
  notes: ReleaseNotes;
  /** Homebrew 那一档要执行的命令。由 Rust 给出，界面上不再写一遍 */
  command?: string | null;
}

export interface ReleaseNotes {
  zh: string | null;
  en: string | null;
}

/** 中文界面读中文，其余读英文。旧清单可能缺一份。 */
export function releaseNotesFor(notes: ReleaseNotes, lang: Lang): string | undefined {
  return (lang === "zh" || lang === "zh-Hant" ? notes.zh : notes.en)?.trim() || undefined;
}

// 只保留最近一次成功的说明。WebView 禁用存储时仍然可以在线读取。
const NOTES_CACHE = "update.releaseNotes";

export function cachedNotes(version: string): ReleaseNotes | undefined {
  try {
    const entry = JSON.parse(window.localStorage.getItem(NOTES_CACHE) ?? "null");
    if (entry?.version !== version) return;
    return {
      zh: typeof entry.zh === "string" ? entry.zh : null,
      en: typeof entry.en === "string" ? entry.en : null,
    };
  } catch {
    return;
  }
}

export function cacheNotes(version: string, notes: ReleaseNotes) {
  try {
    window.localStorage.setItem(NOTES_CACHE, JSON.stringify({ version, zh: notes.zh, en: notes.en }));
  } catch {
    // 存储空间不足不影响这次显示。
  }
}

/** 按下安装之后走到了哪一步。 */
export type Step =
  | { step: "downloading" }
  | { step: "waiting"; in_flight: number }
  | { step: "installing" }
  | { step: "restarting" };

/**
 * 这一档能不能在窗口里直接装。
 *
 * **Homebrew 那一档不能。**应用自己把包换掉之后，Homebrew 记的版本指向
 * 一个已经不在磁盘上的版本，下一次 `brew upgrade` 会把旧的那版盖回来。
 * Rust 那一侧也挡着；这里再判断一次，是因为多出来的那个按钮本身就是错
 * 的 —— 它承诺了一件做不到的事，用户要点下去才知道。
 */
export function canInstall(install: Install): boolean {
  return install === "standalone" || install === "portable";
}

const MB = 1_048_576;

function mb(bytes: number): string {
  return (bytes / MB).toFixed(1);
}

/**
 * 当前这一步说成一句话。
 *
 * **总长未知时不报总长。**服务器没给 Content-Length 的时候，一句
 * 「7.2 / 0.0 MB」是在编一个数。
 */
export function describeStep(step: Step, done: number, total: number | null): string {
  const t = textOf(updateText);
  switch (step.step) {
    case "downloading":
      return total ? t.downloadingOf(mb(done), mb(total)) : t.downloading(mb(done));
    case "waiting":
      return t.waiting(step.in_flight);
    case "installing":
      return t.installing;
    case "restarting":
      return t.restarting;
  }
}
