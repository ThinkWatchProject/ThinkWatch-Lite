import { expect, test } from "@playwright/test";
import type {} from "../shots/drive";

test("upstream drag changes the built-in group and the order survives reload", async ({ page }) => {
  await page.goto("/scripts/shots/index.html?scene=upstreams&lang=zh");
  await page.waitForFunction(() => window.__shot?.state === "ready");
  const rows = page.locator("tr[data-reorder-scope]");
  const names = () => rows.evaluateAll((list) => list.map((row) => row.getAttribute("data-row")));
  await expect.poll(() => rows.count()).toBeGreaterThan(1);
  const initial = await names();
  const checkbox = rows.first().getByRole("checkbox");
  await checkbox.click();
  await expect(checkbox).toBeChecked();

  const cell = rows.first().locator("td").nth(1);
  await cell.click();
  const editor = page.getByRole("dialog", { name: "编辑提供商" });
  await expect(editor).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(editor).toBeHidden();

  const from = (await cell.boundingBox())!;
  const x = from.x + from.width / 2;
  const y = from.y + from.height / 2;
  const bottom = page.viewportSize()!.height - 4;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x, bottom, { steps: 12 });
  const preview = page.locator(".row-reorder-overlay");
  await expect(preview).toBeVisible();
  await expect(rows.last()).toHaveClass(/shadow-\[inset_0_-2px/);
  await page.mouse.up();

  const reordered = [...initial.slice(1), initial[0]];
  await expect.poll(names).toEqual(reordered);
  await expect(editor).toBeHidden();
  await expect(preview).toHaveCount(0);
  await page.reload();
  await page.waitForFunction(() => window.__shot?.state === "ready");
  await expect.poll(names).toEqual(reordered);

  await page.getByRole("button", { name: "路由", exact: true }).click();
  await page.getByRole("tab", { name: "策略组" }).click();
  const builtIn = page.getByRole("row", { name: /^全部上游 / });
  await expect(builtIn.locator(".font-mono")).toHaveText(reordered.map((name) => name!));
});

test("a rejected upstream reorder restores the order from Core", async ({ page }) => {
  await page.goto("/scripts/shots/index.html?scene=upstreams&lang=zh");
  await page.waitForFunction(() => window.__shot?.state === "ready");
  await page.evaluate(() => {
    const ctx = window as unknown as {
      __TAURI_INTERNALS__: { invoke(cmd: string, args?: Record<string, unknown>): Promise<unknown> };
    };
    const invoke = ctx.__TAURI_INTERNALS__.invoke;
    ctx.__TAURI_INTERNALS__.invoke = (cmd, args) =>
      invoke(cmd, cmd === "reorder_upstreams" ? { ...args, baseVersion: "outdated" } : args);
  });
  const rows = page.locator("tr[data-reorder-scope]");
  const names = () => rows.evaluateAll((list) => list.map((row) => row.getAttribute("data-row")));
  await expect.poll(() => rows.count()).toBeGreaterThan(1);
  const initial = await names();
  await rows.first().press("Alt+ArrowDown");
  await expect(page.getByText("无法保存列表顺序")).toBeVisible();
  await expect.poll(names).toEqual(initial);
});

test("provider connection keeps the auth header beside the network settings and the footer in view", async ({ page }) => {
  await page.goto("/scripts/shots/index.html?scene=upstreams&lang=zh");
  await page.waitForFunction(() => window.__shot?.state === "ready");
  await page.getByRole("button", { name: "添加提供商", exact: true }).first().click();
  const dialog = page.getByRole("dialog", { name: "添加提供商" });
  await dialog.getByRole("button", { name: /Anthropic/ }).click();
  await dialog.locator("#up-key").fill("example-key");
  await expect(dialog.getByText("●".repeat(10), { exact: true })).toBeVisible();
  await expect(dialog.getByRole("heading", { name: "自定义请求头" })).toBeVisible();
  const body = dialog.locator('[data-slot="upstream-dialog-body"]');
  const main = body.locator("section").first();
  const rail = body.locator("aside");
  const left = (await main.boundingBox())!;
  const right = (await rail.boundingBox())!;
  expect(right.x).toBeGreaterThanOrEqual(left.x + left.width - 1);
  expect(await body.evaluate((el) => el.scrollHeight - el.clientHeight)).toBeLessThanOrEqual(1);

  await page.setViewportSize({ width: 390, height: 640 });
  await dialog.getByRole("button", { name: "添加请求头" }).click();
  await rail.scrollIntoViewIfNeeded();
  const stackedMain = (await main.boundingBox())!;
  expect((await rail.boundingBox())!.y).toBeGreaterThanOrEqual(stackedMain.y + stackedMain.height - 1);
  expect(await body.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await expect(dialog.getByRole("button", { name: "下一步" })).toBeInViewport({ ratio: 1 });
});
