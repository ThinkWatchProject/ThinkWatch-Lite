import { expect, test } from "@playwright/test";
import type { Offer } from "@/updateFlow";

test.use({ viewport: { width: 480, height: 550 } });

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    const offer: Offer = {
      install: "homebrew", current: "2026.12.18", version: "2026.12.19",
      command: "brew upgrade --cask thinkwatch-lite", notes: { zh: null, en: null },
    };
    // 模拟 Tauri 的更新窗口。通过 DOM 事件切换待更新版本，保留真实的 React 订阅和缓存。
    const callbacks: Array<() => void> = [];
    Object.assign(window, {
      __TW_LANG__: "zh",
      __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener() {} },
      __TAURI_INTERNALS__: {
        metadata: { currentWindow: { label: "update" } },
        transformCallback: (callback: () => void) => callbacks.push(callback) - 1,
        invoke: async (cmd: string, args: { version: string; event: string; handler: number }) => {
          if (cmd === "plugin:event|listen" && args.event === "update-found") {
            window.addEventListener("next-version", () => {
              offer.version = "2026.12.20";
              callbacks[args.handler]?.();
            });
          }
          if (cmd === "update_pending") return { ...offer };
          if (cmd === "update_notes") return (await fetch("/notes/" + args.version)).json();
          if (cmd === "update_open_release") document.title = args.version;
        },
      },
    });
  });
});

test("Homebrew shows the upgrade command while loading, retries and caches the matching release", async ({ page }) => {
  let calls = 0;
  let fail!: () => void;
  const hold = new Promise<void>((resolve) => { fail = resolve; });
  await page.route("**/notes/2026.12.19", async (route) => {
    await hold;
    if (++calls <= 2) await route.abort();
    else await route.fulfill({ json: { zh: "- 更新内容", en: "- New" } });
  });
  await page.addInitScript(() => {
    if (!localStorage.getItem("update.releaseNotes")) {
      localStorage.setItem("update.releaseNotes", JSON.stringify({ version: "2026.12.18", zh: "旧版" }));
    }
  });
  await page.goto("/");
  await expect(page.getByText("正在加载更新日志…")).toBeVisible();
  await expect(page.getByRole("button", { name: "复制命令" })).toBeEnabled();
  fail();
  await expect(page.getByText("暂时无法加载更新日志。")).toBeVisible();
  expect(calls).toBe(2);
  await page.getByText("在 GitHub 查看").click();
  await expect(page).toHaveTitle("2026.12.19");
  await page.getByText("重试").click();
  await expect(page.getByRole("region", { name: "本次更新" })).toContainText("更新内容");
  await page.reload();
  await expect(page.getByText("更新内容")).toBeVisible();
  expect(calls).toBe(3);
});

test("a late response cannot replace a newer version or its cache", async ({ page }) => {
  let finish!: () => void;
  const hold = new Promise<void>((resolve) => { finish = resolve; });
  await page.route("**/notes/2026.12.19", async (route) => {
    await hold;
    await route.fulfill({ json: { zh: "旧说明", en: null } });
  });
  await page.route("**/notes/2026.12.20", (route) => route.fulfill({ json: { zh: "新说明", en: null } }));
  const first = page.waitForRequest("**/notes/2026.12.19");
  await page.goto("/");
  await first;
  await page.evaluate(() => window.dispatchEvent(new Event("next-version")));
  await expect(page.getByText("新说明")).toBeVisible();
  const last = page.waitForEvent("requestfinished", (req) => req.url().endsWith("/notes/2026.12.19"));
  finish();
  await last;
  await expect(page.getByRole("region")).toHaveText("新说明");
  expect(await page.evaluate(() => JSON.parse(localStorage.getItem("update.releaseNotes")!).version)).toBe("2026.12.20");
});
