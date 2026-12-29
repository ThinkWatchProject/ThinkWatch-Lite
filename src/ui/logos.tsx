import { cn } from "@/lib/utils";
import { GLYPHS, type GlyphId } from "./logo-data";

/**
 * 上游厂商和客户端应用的标志。**单色**：一律 `currentColor`，跟着文字色走，和
 * 界面的黑白灰放在一起；不用各家的品牌色。认不出来的画一个带首字母的小方块。
 *
 * 三个入口：
 *
 *   <Logo id="anthropic" />                          // 已知是哪一个
 *   <UpstreamLogo name={p.name} baseUrl={p.base_url} protocol={p.protocol} />
 *   <ClientLogo id="claude-code" name="Claude Code" />
 *
 * 尺寸默认 16px（表格行、列表项）；页头、空状态用 20–24。标志和旁边的文字之间
 * 留 `gap-2`。颜色：表格里用 `text-muted-foreground`，选中或标题里用前景色。
 */

export type { GlyphId } from "./logo-data";

export function Logo({
  id,
  size = 16,
  className,
  title,
}: {
  id: GlyphId;
  size?: number;
  className?: string;
  /** 读屏用。旁边已经写着名字时不传（默认隐藏） */
  title?: string;
}) {
  const g = GLYPHS[id] as (typeof GLYPHS)[GlyphId] & { viewBox?: string; nonzero?: boolean };
  return (
    <svg
      data-slot="logo"
      viewBox={g.viewBox ?? "0 0 24 24"}
      width={size}
      height={size}
      fill="currentColor"
      fillRule={g.nonzero ? undefined : "evenodd"}
      role={title ? "img" : undefined}
      aria-label={title}
      aria-hidden={title ? undefined : true}
      className={cn("shrink-0", className)}
    >
      {g.paths.map((p, i) =>
        typeof p === "string" ? <path key={i} d={p} /> : <path key={i} d={p.d} fillOpacity={p.o} />,
      )}
    </svg>
  );
}

/**
 * 认不出来时的方块：名字的第一个字符，圆角细边框。和标志同样大小、同样颜色，
 * 在一列里对得齐。
 */
export function LetterTile({ name, size = 16, className }: { name: string; size?: number; className?: string }) {
  const ch = Array.from(name.trim().replace(/^[^\p{L}\p{N}]+/u, ""))[0]?.toUpperCase() ?? "?";
  // 画成 SVG 而不是带字的 span：基线在底边，和标志一样，夹在一行字里时对齐方式通用
  return (
    <svg
      data-slot="logo"
      aria-hidden
      viewBox={`0 0 ${size} ${size}`}
      width={size}
      height={size}
      className={cn("shrink-0", className)}
    >
      <rect
        x={0.5}
        y={0.5}
        width={size - 1}
        height={size - 1}
        rx={3.5}
        fill="none"
        stroke="currentColor"
        strokeOpacity={0.35}
      />
      <text
        x={size / 2}
        y={size / 2}
        textAnchor="middle"
        dominantBaseline="central"
        fill="currentColor"
        fontSize={Math.max(8, Math.round(size * 0.58))}
        fontWeight={600}
      >
        {ch}
      </text>
    </svg>
  );
}

/** 地址（主机名）上的特征 → 厂商。先比地址，地址认不出再比名字 */
const HOSTS: [RegExp, GlyphId][] = [
  [/(^|\.)anthropic\.com$/, "anthropic"],
  [/(^|\.)(openai\.azure\.com|azure\.com|azure-api\.net|cognitiveservices\.azure\.com)$/, "azure"],
  [/(^|\.)(openai\.com|chatgpt\.com)$/, "openai"],
  [/(^|\.)openrouter\.ai$/, "openrouter"],
  [/(^|\.)deepseek\.com$/, "deepseek"],
  [/(^|\.)(generativelanguage|aiplatform)\.googleapis\.com$/, "gemini"],
  [/(^|\.)z\.ai$/, "zai"],
  [/(^|\.)bigmodel\.cn$/, "zhipu"],
  [/(^|\.)kimi\.(com|ai)$/, "kimi"],
  [/(^|\.)moonshot\.(cn|ai)$/, "moonshot"],
  [/(^|\.)(dashscope(-intl)?\.aliyuncs\.com|qwen\.ai)$/, "qwen"],
  [/(^|\.)x\.ai$/, "xai"],
  [/(^|\.)mistral\.ai$/, "mistral"],
  [/(^|\.)groq\.com$/, "groq"],
  [/(^|\.)bedrock(-runtime)?(-fips)?\.[a-z0-9-]+\.amazonaws\.com$/, "bedrock"],
];

/** 名字里的特征 → 厂商。只在地址认不出（中转、自建）时用 */
const NAMES: [RegExp, GlyphId][] = [
  [/anthropic|claude/, "anthropic"],
  [/azure/, "azure"],
  [/openai|chatgpt|gpt/, "openai"],
  [/openrouter/, "openrouter"],
  [/deepseek/, "deepseek"],
  [/gemini|google|vertex/, "gemini"],
  [/ollama/, "ollama"],
  [/^z-?ai|zai\b/, "zai"],
  [/zhipu|bigmodel|glm/, "zhipu"],
  [/kimi/, "kimi"],
  [/moonshot/, "moonshot"],
  [/qwen|dashscope|tongyi|bailian/, "qwen"],
  [/xai|grok/, "xai"],
  [/mistral/, "mistral"],
  [/groq/, "groq"],
  [/bedrock|aws/, "bedrock"],
];

function hostOf(url: string | null | undefined): string {
  if (!url) return "";
  try {
    return new URL(url).hostname.toLowerCase();
  } catch {
    return "";
  }
}

/**
 * 上游是哪家。**按地址认，不按名字**：名字是用户起的（`relay-hk`），地址才说
 * 请求实际发去哪。地址是中转站或本机时才看名字（`ollama` 在 127.0.0.1:11434）。
 * 认不出来返回 `null`。
 */
export function upstreamGlyph(u: {
  name?: string | null;
  baseUrl?: string | null;
  protocol?: string | null;
}): GlyphId | null {
  const host = hostOf(u.baseUrl);
  for (const [re, id] of HOSTS) if (re.test(host)) return id;
  if (u.protocol === "bedrock") return "bedrock";
  if (/:11434(\/|$)/.test(u.baseUrl ?? "")) return "ollama";
  const name = (u.name ?? "").toLowerCase();
  for (const [re, id] of NAMES) if (re.test(name)) return id;
  return null;
}

/** 上游的标志；认不出来画首字母方块 */
export function UpstreamLogo({
  name,
  baseUrl,
  protocol,
  size = 16,
  className,
}: {
  name: string;
  baseUrl?: string | null;
  protocol?: string | null;
  size?: number;
  className?: string;
}) {
  const id = upstreamGlyph({ name, baseUrl, protocol });
  return id ? <Logo id={id} size={size} className={className} /> : <LetterTile name={name} size={size} className={className} />;
}

/** 客户端 id（`tw-adopt` 里的那份，也认显示名和请求头推测出的应用名）→ 标志 */
const CLIENTS: Record<string, GlyphId> = {
  claudecode: "claudecode",
  claude: "claudecode",
  claudedesktop: "claude",
  codex: "codex",
  codexcli: "codex",
  chatgpt: "openai",
  opencode: "opencode",
  cursor: "cursor",
  antigravity: "antigravity",
  antigravitycli: "antigravity",
  agy: "antigravity",
  cline: "cline",
  zed: "zed",
  zededitor: "zed",
  windsurf: "windsurf",
  dsh: "deepseek",
  deepseekharness: "deepseek",
  // Lobe Icons 的 Pi Agent（pi.dev）。它的分支 oh-my-pi 没有标志，画首字母方块
  pi: "pi",
  // xAI 的 Grok Build 用 Grok 的标志；Qwen Code 用通义千问的；Hermes Agent 有它自己的
  grokbuild: "xai",
  grok: "xai",
  minimaxcode: "minimax",
  mcode: "minimax",
  minimaxcodeplugin: "minimax",
  minimaxcodeproject: "minimax",
  qwencode: "qwen",
  qwen: "qwen",
  hermesagent: "hermesagent",
  hermes: "hermesagent",
};

/** 客户端是哪个。`claude-code`、`Claude Code`、`claude_code` 都认。认不出来返回 `null` */
export function clientGlyph(idOrName: string | null | undefined): GlyphId | null {
  const k = (idOrName ?? "").toLowerCase().replace(/[^a-z0-9]/g, "");
  return CLIENTS[k] ?? null;
}

/** 客户端的标志；认不出来画首字母方块（用 `name`，没有就用 `id`） */
export function ClientLogo({
  id,
  name,
  size = 16,
  className,
}: {
  id: string;
  name?: string;
  size?: number;
  className?: string;
}) {
  const g = clientGlyph(id) ?? clientGlyph(name);
  return g ? <Logo id={g} size={size} className={className} /> : <LetterTile name={name ?? id} size={size} className={className} />;
}

/**
 * 模型名里的特征 → 出它的那一家。**按模型认，不按上游认**：同一个 `claude-sonnet-5` 走
 * 官方、走中转都是 Claude。带前缀的（`anthropic/claude-sonnet-5`、
 * `us.anthropic.claude-…`、`qwen/qwen3-coder`）一样认得。
 *
 * Claude 用 Claude 的标志，不用 Anthropic 的：上游那一列才是 Anthropic。
 */
const MODELS: [RegExp, GlyphId][] = [
  [/claude/, "claude"],
  [/gemini|gemma/, "gemini"],
  [/deepseek/, "deepseek"],
  [/(^|[^a-z])(glm|chatglm|codegeex)/, "zhipu"],
  [/kimi/, "kimi"],
  [/moonshot/, "moonshot"],
  [/qwen|qwq|qvq/, "qwen"],
  [/grok/, "xai"],
  [/mistral|mixtral|codestral|devstral|magistral|ministral|pixtral/, "mistral"],
  // OpenAI 放在最后：`o3`、`o4-mini` 这种短名只在别的都认不出时才算
  [/gpt|chatgpt|codex|dall-e|whisper|text-embedding|openai|(^|[/.])o\d(-|$)/, "openai"],
];

/** 模型是哪一家出的。认不出来（自建的、没见过的名字）返回 `null` */
export function modelGlyph(name: string | null | undefined): GlyphId | null {
  const n = (name ?? "").toLowerCase();
  if (!n) return null;
  for (const [re, id] of MODELS) if (re.test(n)) return id;
  return null;
}

/** 模型的标志；认不出来画首字母方块（取最后一段：`meta-llama/llama-3` 画 L，不画 M） */
export function ModelLogo({ name, size = 16, className }: { name: string; size?: number; className?: string }) {
  const id = modelGlyph(name);
  return id ? (
    <Logo id={id} size={size} className={className} />
  ) : (
    <LetterTile name={name.split("/").pop() ?? name} size={size} className={className} />
  );
}
