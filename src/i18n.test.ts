import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import ts from "typescript";
import { describe, expect, it } from "vitest";
import { getLang, localeTag, messages, preferredLanguage, setLang, textOf } from "./i18n";

describe("界面语言", () => {
  const m = messages(
    { title: "用量概览", failed: (n: number) => `${n} 次失败` },
    { title: "Usage", failed: (n: number) => `${n} failed` },
    { ja: { title: "使用量" }, "zh-Hant": { title: "用量總覽" }, ko: { title: "사용량" }, es: { title: "Uso" } },
  );

  it("按当前语言取文案，换了语言立刻换", () => {
    setLang("zh");
    expect(textOf(m).title).toBe("用量概览");
    expect(textOf(m).failed(3)).toBe("3 次失败");
    setLang("en");
    expect(getLang()).toBe("en");
    expect(textOf(m).failed(3)).toBe("3 failed");
    setLang("ja");
    expect(localeTag(getLang())).toBe("ja");
    expect(textOf(m).title).toBe("使用量");
    expect(textOf(m).failed(3)).toBe("3 failed");
    setLang("ko");
    expect(textOf(m).title).toBe("사용량");
    setLang("es");
    expect(textOf(m).title).toBe("Uso");
    setLang("zh-Hant");
    expect(localeTag(getLang())).toBe("zh-Hant");
    expect(textOf(m).title).toBe("用量總覽");
    expect(textOf(m).failed(3)).toBe("3 次失败");
    setLang("zh");
  });

  it("matches the first supported system language and falls back to English", () => {
    expect(preferredLanguage(["fr-FR", "ja-JP", "en-US"])).toBe("ja");
    expect(preferredLanguage(["en-GB", "ja-JP"])).toBe("en");
    expect(preferredLanguage(["zh-Hant-TW", "ja-JP"])).toBe("zh-Hant");
    expect(preferredLanguage(["zh_HK.UTF-8"])).toBe("zh-Hant");
    expect(preferredLanguage(["zh-Hans-TW"])).toBe("zh");
    expect(preferredLanguage(["ko-KR", "en-US"])).toBe("ko");
    expect(preferredLanguage(["fr-CA", "es-419", "en-US"])).toBe("es");
    expect(preferredLanguage(["fr-FR", "de-DE"])).toBe("en");
  });
});

/**
 * **界面上的字只能写在 `*.i18n.ts(x)` 里。**
 *
 * 直接写进组件的中文，换到英文界面时就是一句漏翻 —— 而且没有东西会告诉
 * 你，直到有人正好看见那一屏。这里用 TypeScript 自己的语法树找字符串和
 * JSX 文本，注释不算（注释是写给开发者的，照样用中文）。
 */
const CJK = /[\u3400-\u9fff\u3000-\u30ff\uff00-\uffef]/;

function files(dir: string): string[] {
  const out: string[] = [];
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    const p = join(dir, e.name);
    if (e.isDirectory()) out.push(...files(p));
    else if (/\.(ts|tsx)$/.test(e.name)) out.push(p);
  }
  return out;
}

/** 词表、语言模块本身、测试：这些地方本来就该有中文 */
function exempt(path: string): boolean {
  return /\.i18n\.tsx?$/.test(path) || path.startsWith(join("src", "i18n")) || /\.test\.tsx?$/.test(path);
}

/** 一个文件里带中文的字符串字面量和 JSX 文本 */
function chineseLiterals(path: string): string[] {
  const text = readFileSync(path, "utf8");
  const kind = path.endsWith(".tsx") ? ts.ScriptKind.TSX : ts.ScriptKind.TS;
  const sf = ts.createSourceFile(path, text, ts.ScriptTarget.Latest, true, kind);
  const out: string[] = [];
  const visit = (n: ts.Node) => {
    if (
      ts.isStringLiteral(n) ||
      ts.isNoSubstitutionTemplateLiteral(n) ||
      ts.isTemplateHead(n) ||
      ts.isTemplateMiddle(n) ||
      ts.isTemplateTail(n) ||
      ts.isJsxText(n)
    ) {
      if (CJK.test(n.text)) {
        const { line } = sf.getLineAndCharacterOfPosition(n.getStart(sf));
        out.push(`${path}:${line + 1} ${n.text.trim().replace(/\s+/g, " ").slice(0, 40)}`);
      }
    }
    ts.forEachChild(n, visit);
  };
  visit(sf);
  return out;
}

describe("界面文案都在词表里", () => {
  const all = files("src").filter((p) => !exempt(p));

  it("组件和工具函数里不直接写中文", () => {
    const bad = all.flatMap(chineseLiterals);
    expect(bad).toEqual([]);
  });
});
