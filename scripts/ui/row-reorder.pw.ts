import { expect, test, type Locator, type Page } from "@playwright/test";
import type { GroupSave, PluginOrder, PluginView, RouteSave } from "@/types";
import type {} from "../shots/drive";

async function open(page: Page, scene: string) {
  await page.goto(`/scripts/shots/index.html?scene=${scene}&lang=zh`);
  await page.waitForFunction(() => window.__shot?.state === "ready");
}

async function drag(page: Page, handle: Locator, destination: Locator, position: "before" | "after") {
  await handle.scrollIntoViewIfNeeded();
  await destination.scrollIntoViewIfNeeded();
  const from = (await handle.boundingBox())!;
  const to = (await destination.boundingBox())!;
  const x = from.x + from.width / 2;
  await page.mouse.move(x, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(x, to.y + to.height * (position === "before" ? 0.2 : 0.8), { steps: 12 });
  await expect(page.locator(".row-reorder-overlay")).toBeVisible();
  await page.mouse.up();
  await expect(page.locator(".row-reorder-overlay")).toHaveCount(0);
}

test("client rows reorder within their table and persist across reload", async ({ page }) => {
  await open(page, "clients");
  const rows = page.locator("table").filter({ has: page.locator("tr[data-reorder-row]") }).first().locator("tr[data-reorder-row]");
  const ids = () => rows.evaluateAll((items) => items.map((row) => row.getAttribute("data-row")));
  const initial = await ids();
  expect(initial.length).toBeGreaterThan(1);
  await drag(page, rows.first().locator("td").first().locator(".font-medium"), rows.nth(1), "after");
  const expected = [initial[1], initial[0], ...initial.slice(2)];
  await expect.poll(ids).toEqual(expected);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.reload();
  await expect.poll(ids).toEqual(expected);
});

test("route rule and group member drops update their drafts before saving", async ({ page }) => {
  await open(page, "routing");
  await page.evaluate(() => {
    const ctx = window as unknown as {
      __TAURI_INTERNALS__: { invoke(cmd: string, args?: Record<string, unknown>): Promise<unknown> };
      writes: unknown[];
    };
    ctx.writes = [];
    const invoke = ctx.__TAURI_INTERNALS__.invoke;
    ctx.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
      if (cmd === "call" && (args?.endpoint === "UpdateRoute" || args?.endpoint === "UpdateGroup")) {
        ctx.writes.push(args.req);
        return { version: "updated" };
      }
      return invoke(cmd, args);
    };
  });
  const writes = () => page.evaluate(() => (window as unknown as { writes: [RouteSave?, GroupSave?] }).writes);
  await page.getByRole("row", { name: /^default / }).click();
  const route = page.getByRole("dialog", { name: "编辑路由「default」" });
  const rules = route.locator("tr[data-reorder-row]");
  await drag(page, rules.first().getByText("Opus 直连", { exact: true }), rules.nth(1), "after");
  await expect(rules.first()).toContainText("DeepSeek 模型");
  expect(await writes()).toEqual([]);
  await route.getByRole("button", { name: "保存", exact: true }).click();
  await expect.poll(async () => (await writes())[0]?.route.rules.slice(0, 2).map((rule) => rule.name))
    .toEqual(["DeepSeek 模型", "Opus 直连"]);

  await page.getByRole("tab", { name: "策略组" }).click();
  await page.getByRole("row", { name: /^主力 / }).click();
  const group = page.getByRole("dialog", { name: "编辑策略组「主力」" });
  const members = group.locator("tr[data-reorder-row]");
  const initial = await members.evaluateAll((rows) => rows.slice(0, 2).map((row) =>
    row.querySelector("label .truncate")?.textContent));
  await expect(members.nth(1).getByRole("checkbox")).toBeChecked();
  await drag(page, members.first().locator("label .truncate"), members.nth(1), "after");
  await expect(members.first().locator("label .truncate")).toHaveText(initial[1]!);
  await expect(members.nth(1).getByRole("checkbox")).toBeChecked();
  expect(await writes()).toHaveLength(1);
  await group.getByRole("button", { name: "保存", exact: true }).click();
  await expect.poll(async () => (await writes())[1]?.group.providers.slice(0, 2)).toEqual([initial[1], initial[0]]);
});

test("plugin ordering works in the main list and writes only on save", async ({ page }) => {
  await open(page, "overview");
  await page.evaluate(() => {
    const ctx = window as unknown as {
      __TAURI_INTERNALS__: { invoke(cmd: string, args?: Record<string, unknown>): Promise<unknown> };
      pluginOrders: PluginOrder[];
    };
    let plugins: PluginView[] = ["one", "two", "three"].map((id) => ({
      id, name: id, description: id === "one" ? "First plugin with a description" : null,
      enabled: false, on_error: "skip", permissions: [], requests: ["conversation"],
      scope: { clients: [], models: [], upstreams: [] }, reply_mode: "block", settings_schema: [],
      sha256: "", status: { kind: "disabled" },
      stats: { calls: 0, changed: 0, rejected: 0, errors: 0, avg_cpu_us: 0, last_error: null },
    }));
    ctx.pluginOrders = [];
    const invoke = ctx.__TAURI_INTERNALS__.invoke;
    ctx.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
      if (cmd === "call" && args?.endpoint === "Plugins") return plugins;
      if (cmd === "call" && args?.endpoint === "ReorderPlugins") {
        const req = args.req as PluginOrder;
        ctx.pluginOrders.push(req);
        plugins = req.ids.map((id) => plugins.find((p) => p.id === id)!);
        return { version: "updated" };
      }
      return invoke(cmd, args);
    };
  });
  const writes = () => page.evaluate(() => (window as unknown as { pluginOrders: PluginOrder[] }).pluginOrders);
  await page.getByRole("button", { name: "插件", exact: true }).click();
  const rows = page.locator("li[data-plugin]");
  const ids = () => rows.evaluateAll((items) => items.map((row) => row.getAttribute("data-plugin")));
  for (const action of ["取消", "保存"]) {
    await page.getByRole("button", { name: "调整顺序" }).click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await drag(page, rows.first().getByText("one", { exact: true }), rows.last(), "after");
    await expect.poll(ids).toEqual(["two", "three", "one"]);
    expect(await writes()).toEqual([]);
    await page.getByRole("button", { name: action, exact: true }).click();
    await expect.poll(ids).toEqual(action === "取消" ? ["one", "two", "three"] : ["two", "three", "one"]);
  }
  expect(await writes()).toEqual([{ ids: ["two", "three", "one"], base_version: expect.any(String) }]);
});

test("column settings allow drag within a pin group and reject cross-group drops", async ({ page }) => {
  await open(page, "traffic");
  await page.getByRole("button", { name: "列设置" }).click();
  const settings = page.locator("[data-slot=popover-content]");
  const order = () => settings.getByRole("combobox").evaluateAll((list) => list.map((control) => control.getAttribute("aria-label")));
  const initial = await order();
  const row = (name: string) => settings.locator("[data-reorder-row]").filter({ has: page.getByRole("combobox", { name: `${name}列的固定位置` }) });
  await drag(page, row("费用").getByText("费用", { exact: true }), row("时间"), "before");
  await expect.poll(order).toEqual(initial);
  await drag(page, row("费用").getByText("费用", { exact: true }), row("token"), "before");
  const expected = [...initial.slice(0, -2), initial.at(-1), initial.at(-2)];
  await expect.poll(order).toEqual(expected);
  await page.reload();
  await page.getByRole("button", { name: "列设置" }).click();
  await expect.poll(order).toEqual(expected);
});
