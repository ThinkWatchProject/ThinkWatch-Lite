/**
 * 上游页用到的控制面调用。
 *
 * **只是类型化的调用。**名字校验、改名跟随引用、被引用时能不能删、一次
 * 保存写几个版本，全在 core —— 界面多判断一次，就多一处和 core 说法不一致
 * 的可能。
 */
import { invoke } from "@tauri-apps/api/core";
import { call } from "@/control";
import type {
  ChatgptLogin,
  ChatgptLoginMode,
  ChatgptLoginStatus,
  ConfigWritten,
  CostBucketGroup,
  CostGroup,
  LatencyView,
  ManualModelsSave,
  ModelSpecSave,
  TokenRateView,
  PriceQuery,
  PriceSheetSave,
  Protocol,
  ProviderQuota,
  ProviderSave,
  ProviderTest,
  ProxySave,
  ProxyTest,
  ZaiFamily,
  ZaiLogin,
  ZaiLoginStatus,
} from "@/types";

/**
 * `upstream_stats`：一段时间里每个上游的请求与费用、首字节耗时、订阅额度和走势。
 *
 * 每一样**取不到是 `null`，不是空的**：空的读作「24 小时里 0 次请求、$0」，取数失败
 * 时那样写就是编了一个零。见到 `null` 那几格写「—」，页上给一条「统计取不到」。
 */
export interface UpstreamStats {
  costs: CostGroup[] | null;
  latency: LatencyView[] | null;
  /** 生成速度的中位数，按上游 */
  token_rate: TokenRateView[] | null;
  quotas: ProviderQuota[] | null;
  /** 按 `bucketMs` 分格、按上游分开的请求数。**稀疏的**：没有请求的格子不在里面 */
  buckets: CostBucketGroup[] | null;
  /**
   * 按出口分的流量：24 小时、7 天、30 天各一份（起点见 `egressSince`），每一份一个出口一项，
   * `name` 是代理名，直连是空串。代理表那一列。拿不到的那一份是 `null`
   */
  egress: [CostBucketGroup[] | null, CostBucketGroup[] | null, CostBucketGroup[] | null];
}

export const api = {
  createProvider: (save: ProviderSave) => call("CreateProvider", save),
  updateProvider: (name: string, save: ProviderSave) => call("UpdateProvider", save, name),
  reorderProviders: (names: string[], baseVersion: string) =>
    invoke<ConfigWritten>("reorder_upstreams", { names, baseVersion }),
  deleteProvider: (name: string, baseVersion: string) =>
    call("DeleteProvider", { base_version: baseVersion }, name),
  testProvider: (test: ProviderTest) => call("TestProvider", test),
  /** `protocol`：表单里选定的协议，不给就是自动识别 */
  previewProvider: (baseUrl: string, protocol?: Protocol) =>
    call("PreviewProvider", { base_url: baseUrl, protocol }),
  providerModels: (name: string) => call("ProviderModels", null, name),
  refreshProviderModels: (name: string) => call("RefreshProviderModels", null, name),
  /** 立刻重读一次余额（平时 core 自己按时读）。读失败时答的是带着原因的那一份，不是报错 */
  refreshProviderBalance: (name: string) => call("RefreshBalance", null, name),
  /** 手写一个模型的上下文窗口、输出上限、推理、图片输入。四项都空 = 删掉手写的，回到价目表 */
  setModelSpec: (save: ModelSpecSave) => call("SetModelSpec", save),
  /** 换掉一家上游手动添加的模型：交整份清单，空的就是一个都不留 */
  setManualModels: (save: ManualModelsSave) => call("SetManualModels", save),
  /** 补问缺失、失败、过期的清单。**立刻回**，答案随 `models_changed` 到 */
  refreshStaleModels: () => call("RefreshStaleModels", null),
  /**
   * 起点和格宽都由界面给：格子对齐到本地整点（见 `bucketStart`）。`egressSinceMs` 是代理表
   * 那一列流量的三个时间窗的起点（24 小时、7 天、30 天）
   */
  upstreamStats: (sinceMs: number, bucketMs: number, egressSinceMs: [number, number, number]) =>
    invoke<UpstreamStats>("upstream_stats", { sinceMs, bucketMs, egressSinceMs }),
  /** 此刻在途的请求，各带到目前为止的事件。页面半路挂上时用它补齐 */
  inFlight: () => call("InFlight", null),

  createProxy: (save: ProxySave) => call("CreateProxy", save),
  updateProxy: (name: string, save: ProxySave) => call("UpdateProxy", save, name),
  deleteProxy: (name: string, baseVersion: string) =>
    call("DeleteProxy", { base_version: baseVersion }, name),
  testProxy: (test: ProxyTest) => call("TestProxy", test),

  /**
   * 开始登录。浏览器登录默认顺手打开授权页；`open: false` 只拿到登录链接，由用户复制到
   * 别的浏览器里。**地址只拿来显示**：打开、复制都按登录 ID 回到 Rust 侧
   */
  startChatgptLogin: (name: string, proxy: string, mode: ChatgptLoginMode, open = true) =>
    invoke<ChatgptLogin>("start_chatgpt_login", { name, proxy, mode, open }),
  /** 再打开一次：浏览器登录是授权页，设备码登录是输码的验证网址 */
  reopenChatgptLogin: (id: string) => invoke<void>("reopen_chatgpt_login", { id }),
  /** 复制登录链接（设备码登录是验证网址）或设备码。内容由 Rust 侧给：界面拿不到一个写剪贴板的口子 */
  copyChatgptLogin: (id: string, item: "url" | "code") => invoke<void>("copy_chatgpt_login", { id, item }),
  chatgptLoginStatus: (id: string) => call("ChatgptLoginStatus", null, id),
  cancelChatgptLogin: (id: string) => invoke<ChatgptLoginStatus>("cancel_chatgpt_login", { id }),
  /** 开始一次 Z.ai / BigModel 登录。`open` 同 ChatGPT 那一条 */
  startZaiLogin: (family: ZaiFamily, name: string, proxy: string, open = true) =>
    invoke<ZaiLogin>("start_zai_login", { family, name, proxy, open }),
  reopenZaiLogin: (id: string) => invoke<void>("reopen_zai_login", { id }),
  copyZaiLogin: (id: string) => invoke<void>("copy_zai_login", { id }),
  zaiLoginStatus: (id: string) => call("ZaiLoginStatus", null, id),
  cancelZaiLogin: (id: string) => invoke<ZaiLoginStatus>("cancel_zai_login", { id }),

  chatgptUsage: (name: string) => call("ChatgptUsage", null, name),
  chatgptResets: (name: string) => call("ChatgptResets", null, name),
  /** 用掉一张卡。**用掉就回不来**，调用前必须让用户确认 */
  useChatgptReset: (name: string, creditId: string | null, idempotencyKey: string) =>
    call("UseChatgptReset", { credit_id: creditId, idempotency_key: idempotencyKey }, name),

  pricingStatus: () => call("Pricing", null),
  /** 最近 7 天各上游的事实与参照（不给时间窗时 core 数的就是最近 7 天） */
  upstreamHealth: () => call("UpstreamHealth", {}),
  modelData: () => call("ModelData", null),
  refreshModelData: () => call("RefreshModelData", null),
  refreshPricing: () => call("RefreshPricing", null),
  setPriceAutoUpdate: (on: boolean, baseVersion: string) =>
    call("SetPricingAutoUpdate", { on, base_version: baseVersion }),
  queryPrices: (query: PriceQuery) => call("QueryPrice", query),
  priceSheet: (name: string) => call("PriceSheet", null, name),
  createPriceSheet: (save: PriceSheetSave) => call("CreatePriceSheet", save),
  updatePriceSheet: (name: string, save: PriceSheetSave) =>
    call("UpdatePriceSheet", save, name),
  deletePriceSheet: (name: string, baseVersion: string) =>
    call("DeletePriceSheet", { base_version: baseVersion }, name),

  /** 链路测速。不给名字就测全部上游 */
  linkTest: (provider: string | null) => call("L1", { provider }),
  /** 推理测速的费用预估。`providers` 空 = 全部上游 */
  speedQuote: (model: string, providers: string[]) => call("SpeedQuote", { model, providers }),
  speedRun: (model: string, providers: string[]) => call("SpeedRun", { model, providers }),
};
