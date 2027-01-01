import { beforeAll, describe, expect, it } from "vitest";
import { setLang } from "@/i18n";
import { PRESETS, ZAI_ENDPOINTS, presetById } from "./presets";
import { matches } from "./ServiceSection";

// 断言按中文写：不随跑测试那台机器的系统语言变
beforeAll(() => setLang("zh"));

describe("服务类型那一步的格子", () => {
  it("地址不带接口路径：网关把 /v1/… 接在后面", () => {
    for (const p of PRESETS) expect(p.baseUrl).not.toMatch(/\/v1\/?$|\/chat\/completions|\/messages/);
    // OpenRouter 的 OpenAI 兼容接口在 /api/v1/…：地址写到 /api
    expect(presetById("openrouter")).toMatchObject({ baseUrl: "https://openrouter.ai/api", protocol: "openai-chat" });
    expect(presetById("zai").baseUrl).toBe(ZAI_ENDPOINTS.zai);
  });

  it("没有固定地址的（中转、企业网关）名称跟着地址猜，协议自动识别", () => {
    for (const id of ["thinkwatch", "sub2api", "newapi"]) {
      expect(presetById(id)).toMatchObject({ name: "", baseUrl: "", protocol: "" });
    }
  });

  it("协议只在真有得选时给选", () => {
    const choice = PRESETS.filter((p) => p.protocols).map((p) => [p.id, p.protocols]);
    expect(choice).toEqual([
      ["openai", ["openai-chat", "openai-responses"]],
      ["azure", ["openai-chat", "openai-responses"]],
      ["sub2api", "all"],
      ["newapi", "all"],
      ["custom", "all"],
    ]);
  });
});

describe("搜索服务", () => {
  const found = (q: string) => PRESETS.filter((p) => matches(p, q)).map((p) => p.id);

  it("按名称、说明和常用叫法找，不分大小写", () => {
    expect(found("")).toHaveLength(PRESETS.length);
    expect(found("chatgpt")).toEqual(["openai"]);
    expect(found("GLM")).toEqual(["zai"]);
    expect(found("智谱")).toEqual(["zai"]);
    expect(found("aws")).toEqual(["bedrock"]);
    expect(found("中转")).toEqual(["sub2api", "newapi"]);
    expect(found("one api")).toEqual(["newapi"]);
    expect(found("企业网关")).toEqual(["thinkwatch"]);
    expect(found("没有这个")).toEqual([]);
  });
});
