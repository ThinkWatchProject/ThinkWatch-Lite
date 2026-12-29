//! 本机上有哪些 AI 客户端。
//!
//! **两张表的成员不一样。**「能接管 API 端点」和「有 MCP 要管」是两件
//! 事：Claude Code 和 Claude Desktop 两张表都在，别的有的只在其中一张。
//! 初稿把两张表混成一张，就漏掉了 Claude Desktop 的 MCP 配置（它那时还
//! 接管不了，而它的 MCP 配置是危险度第二高的攻击面）—— 漏掉它等于扫描
//! 留了个洞。
//!
//! 这个文件只管第一张表。

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tw_types::{Msg, msg};

use crate::json::Val;
use crate::paths::Loc;

/// 配置文件是什么格式。**决定了怎么做字段级合并，以及哨兵往哪儿放。**
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    /// 严格 JSON，**装不下注释** —— 哨兵退化成同目录的旁文件
    Json,
    Toml,
    Yaml,
    /// YAML 列表，每一行按 `id` 定位：dsh 的 Cordis 补丁，见 [`crate::rows`]
    Rows,
}

impl Format {
    /// 这种格式的文件名后缀（不带点）。指定配置文件时按它核对，免得把 TOML 写进
    /// 一个 `.json` 里
    pub fn extensions(&self) -> &'static [&'static str] {
        match self {
            Format::Json => &["json", "jsonc"],
            Format::Toml => &["toml"],
            Format::Yaml | Format::Rows => &["yml", "yaml"],
        }
    }
}

/// 这种格式的注释前缀。JSON 没有 —— 那时哨兵走旁文件。
pub fn comment_prefix(f: Format) -> Option<&'static str> {
    match f {
        Format::Json => None,
        Format::Toml | Format::Yaml | Format::Rows => Some("#"),
    }
}

/// 配置改完什么时候生效。
///
/// **这个差别真的会让用户困惑**，而它直接决定观察窗口的行为：
/// 对需要重开终端的客户端，「五分钟没收到请求」是完全正常的 —— 用户
/// 可能一整天都没重开过终端。那时弹「是不是没生效」是狼来了。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TakesEffect {
    /// 热重载，下一个请求就走新配置
    Immediately,
    /// **必须关掉终端重开**，否则永远不生效
    OnRestart,
}

impl TakesEffect {
    /// 发给界面的值。接管完成那一屏由界面按它说明什么时候生效 ——
    /// **在那一刻说，不是等五分钟后再说。**
    pub fn slug(&self) -> &'static str {
        match self {
            TakesEffect::Immediately => "immediately",
            TakesEffect::OnRestart => "on_restart",
        }
    }
    /// 接管提示和诊断结论里的那一句。
    pub fn note(&self) -> &'static str {
        match self {
            TakesEffect::Immediately => "The next request uses the new configuration.",
            TakesEffect::OnRestart => {
                "It takes effect once the terminal is reopened; until then the gateway sees nothing from this client."
            }
        }
    }
    /// 该不该设「还没收到请求」的超时提示。
    pub fn warns_when_silent(&self) -> bool {
        matches!(self, TakesEffect::Immediately)
    }
}

/// 我们对这一条了解到什么程度。**要显示在界面上。**
///
/// 表格自己就标了「前五个在这台机器上实测存在，后四个
/// 是查证过字段但本机没装」。把这个区别丢掉，等于把「我跑过」和「我读过
/// 文档」说成同一件事 —— 而它们出错的概率差一个数量级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Verified {
    /// 在本机用一个本地嗅探器实跑验证过：请求真的到了，头长这样
    Measured,
    /// 字段名从上游二进制或文档里查过，但没有实跑
    FieldsOnly,
}

impl Verified {
    /// 发给界面的值。
    pub fn slug(&self) -> &'static str {
        match self {
            Verified::Measured => "measured",
            Verified::FieldsOnly => "fields_only",
        }
    }
    /// 这一条我们了解到什么程度，说成一句话。
    ///
    /// **一整句，不是半截。**它会被接到另一句前面（接管说明里那条
    /// 「收到第一个请求之前别当成已生效」），半截话接上去读出来是
    /// 「…on this machine Do not take it…」—— 中间没有停顿，后半句还
    /// 小写开头。[`TakesEffect::note`] 早就是整句的，这里跟上。
    pub fn note(&self) -> &'static str {
        match self {
            Verified::Measured => "It was checked by actually running it on this machine.",
            Verified::FieldsOnly => {
                "The field names are verified; it has not been run on this machine."
            }
        }
    }
}

/// 一个能接管的客户端。
#[derive(Debug, Clone)]
pub struct Client {
    pub id: &'static str,
    pub name: &'static str,
    /// 配置文件。**多数只有一个**；同一份配置能写在几个文件里的（opencode），
    /// 按优先级从高到低列全，写哪一个见 [`Client::config_index`]。
    pub config: &'static [Loc],
    pub format: Format,
    pub takes_effect: TakesEffect,
    /// 优先级比主配置更高、会盖住我们的那些文件（诊断链）。
    ///
    /// **检测阶段就要扫**：cc-switch 的 #6828 就是栽在
    /// `settings.local.json` 上 —— 我们写了 `settings.json`，而那边的
    /// 残留把它遮住了，用户看到的是「接管了但没生效」。
    pub shadowed_by: &'static [Loc],
    /// 接管的代价。**接管确认对话框要把它们列出来，不能等用户自己发现**
    /// —— 这些不是我们的 bug，但用户会算到我们头上。
    ///
    /// 每条是「码，英文原句」。码给桌面版查中文，英文原句给命令行和
    /// 不认识这个码的客户端。
    pub costs: &'static [(&'static str, &'static str)],
    pub verified: Verified,
    /// 判断「这台机器上装了它吗」的痕迹。
    ///
    /// 不能只看配置文件在不在：`.aider.conf.yml` 这种，没接管过的用户
    /// 本来就没有；而 `~/.claude/` 这种，装了就一定有。
    pub marker: &'static [Loc],
    /// 认得出它的进程名开头。诊断「客户端没重启」要用。
    ///
    /// **是开头，不是全名**：Linux 的进程名截到 15 个字节，带目标三元组的
    /// 二进制名（`codex-x86_64-unknown-linux-musl`）截完只剩前面一段。
    pub process: &'static [&'static str],
    /// 它会读的环境变量。扫 shell 配置时找这些名字。
    pub env_vars: &'static [&'static str],
    /// 密钥不在配置文件里、要在客户端自己的界面里填时，手动配置多出来的那一步
    /// （「码，英文原句」）。只有 Zed 是这样：它的密钥走自己的凭据存储。
    pub key_elsewhere: Option<(&'static str, &'static str)>,
    /// 模型清单要写进它的配置（opencode、Pi、oh-my-pi）：接管时写一份网关对这把密钥答的
    /// 清单，上游或路由变了之后客户端页提示更新。别的客户端自己去问网关。
    pub writes_models: bool,
    /// 它自己会重读配置，改完不用重启。**装着的版本说了算**，见 [`Client::here`]
    pub reloads: bool,
    /// 它的配置文件优先级**高于**真实 shell 环境变量。
    ///
    /// Claude Code 是这样（`env` 块会盖住 shell 里的 export），所以对它
    /// 来说 `.zshrc` 里的残留不是问题；对 Codex 这类读环境变量的客户端
    /// 就是问题。**同一条发现，对不同客户端的结论相反** —— 不区分的话
    /// 就会给出一条错误的诊断。
    pub config_beats_env: bool,
    /// 用户在客户端页为这台电脑上的它指定的配置文件：它读的不是默认位置那一份时
    /// （`CLAUDE_CONFIG_DIR`、`CODEX_HOME` 挪过，或者装在别处）。**给了就只认它**：
    /// 不在几个候选里挑，被盖住的文件也到它所在的目录里找（见 [`Client::shadow_paths`]）。
    /// 表里都是 `None`，由桌面端按用户的设置填上；WSL 里的不填。
    pub custom_config: Option<PathBuf>,
}

/// 网关这一侧的地址和钥匙。
#[derive(Debug, Clone)]
pub struct Gateway {
    /// 形如 `http://127.0.0.1:8080`，**不带尾斜杠、不带 `/v1`**
    pub base: String,
    /// 给这个客户端的专属密钥。`None` = 网关不要求鉴权。
    ///
    /// 专属密钥的意义在于**客户端识别**，这样规则里才能写
    /// `when: { client: claude-code }`。
    pub key: Option<String>,
    /// 这把密钥能用的模型：网关的 `GET /v1/models` 对它答的。只有要把模型写进
    /// 配置的客户端（[`Client::writes_models`]）用得上，别的留空。
    pub models: Vec<ModelCard>,
}

/// 网关列出的一个模型：名字，加上客户端要照着跑的几项规格。
///
/// 规格只有网关答了才有（`GET /v1/models` 的 `context_window`、`max_output_tokens`、
/// `supports_reasoning`、`input_modalities`），**不知道就是 `None`，写配置时整项不写** ——
/// 客户端会用自己的默认值或者按名字查它自带的目录，一个编出来的数它却会照着截断对话。
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ModelCard {
    pub id: String,
    /// 一次最多输入多少 token，也就是上下文窗口
    pub context_window: Option<u64>,
    /// 一次最多输出多少 token
    pub max_output_tokens: Option<u64>,
    /// 会不会推理
    pub reasoning: Option<bool>,
    /// 收不收图
    pub image_input: Option<bool>,
}

/// 网关接收的推理强度。上游方言的转换、拒收某一档后的重试由 core 统一处理，
/// 这是客户端交给网关的选择，不是上游原生能力的名单。
pub(crate) const REASONING_EFFORTS: [&str; 6] =
    ["minimal", "low", "medium", "high", "xhigh", "max"];

impl ModelCard {
    /// 只有名字、规格一项都不知道的
    pub fn named(id: impl Into<String>) -> ModelCard {
        ModelCard {
            id: id.into(),
            ..Default::default()
        }
    }
}

impl From<&str> for ModelCard {
    fn from(id: &str) -> Self {
        ModelCard::named(id)
    }
}

impl From<String> for ModelCard {
    fn from(id: String) -> Self {
        ModelCard::named(id)
    }
}

impl Gateway {
    /// 接管时写进去的那一份：地址、为它发的那把密钥、这把密钥能用的模型
    pub fn keyed(base: &str, key: &str, models: Vec<ModelCard>) -> Gateway {
        Gateway {
            base: base.to_string(),
            key: Some(key.to_string()),
            models,
        }
    }

    /// 带 `/v1` 的地址：OpenAI 形状的客户端拼的是 `{base}/chat/completions` 这种
    pub(crate) fn v1(&self) -> String {
        format!("{}/v1", self.base.trim_end_matches('/'))
    }
}

/// 网关列出来的模型，同名的只算第一个，先后照网关答的。写进配置的清单都过一遍：JSON 对象
/// 里重复的键、TOML 里两张同名的表，各家解析器认哪一个说法不一
pub(crate) fn unique(models: &[ModelCard]) -> Vec<&ModelCard> {
    let mut seen = std::collections::HashSet::new();
    models
        .iter()
        .filter(|m| seen.insert(m.id.as_str()))
        .collect()
}

/// 网关不要密钥时，在要写密钥的地方写的那个值（Qwen Code 的 `settings.env`、Grok Build 的
/// `api_key`）。**不能留空**：留空的话这两个客户端都会退回用户自己的凭据（各自为什么见
/// [`crate::qwen::edits`]、[`crate::grok`] 文件开头）。这个值什么都打不开，网关会以「没有
/// 这把密钥」拒绝；打码时认得它，它不是谁的密钥
pub(crate) const NO_KEY: &str = "no-key";

/// 我们要往配置里写的一个字段。
///
/// **这张表就是那个白名单，而它枚举的是「我们要写什么」** —— 有限、封闭、
/// 不会增长。cc-switch 的白名单枚举的是「要保留什么」，那是个它不控制、
/// 还在增长的集合，所以 147 个 commit 之后整个撤回了。
#[derive(Debug, Clone)]
pub struct Edit {
    pub path: Vec<String>,
    /// TOML has no null: a null edit removes this field while retaining its
    /// original value for restoration. JSON/YAML nulls remain literal values.
    pub value: Val,
    /// 这个值是密钥。决定它进不进旁文件、要不要提示权限。
    pub secret: bool,
}

fn e(path: &[&str], value: Val) -> Edit {
    Edit {
        path: path.iter().map(|s| s.to_string()).collect(),
        value,
        secret: false,
    }
}
fn secret(path: &[&str], value: Val) -> Edit {
    Edit {
        path: path.iter().map(|s| s.to_string()).collect(),
        value,
        secret: true,
    }
}

/// 我们给自己在各客户端里用的 provider id。
///
/// Codex 的 `openai` / `ollama` / `lmstudio` 是保留 id，不能撞。
pub const PROVIDER_ID: &str = "thinkwatch";

/// Zed 的进程名。
///
/// 三个平台各是各的，照 Zed 自己的打包脚本：macOS 上是
/// `Zed.app/Contents/MacOS/zed`（`ps` 给的是路径，取最后一段就是小写的
/// `zed`）；Linux 的包把编辑器放在 `libexec/zed-editor`，`bin/zed` 只是个
/// 命令行前端 —— 认前者，否则一个挂着 `--wait` 的命令行会被当成编辑器；
/// Windows 上是 `Zed.exe`。
const ZED_PROCESS: &str = if cfg!(windows) {
    "Zed"
} else if cfg!(target_os = "macos") {
    "zed"
} else {
    "zed-editor"
};

/// 表一：能接管 API 端点的。
///
/// 字段名都对应上游当前文档，不是猜的。
pub fn adoptable() -> Vec<Client> {
    vec![
        Client {
            id: "claude-code",
            name: "Claude Code",
            config: &[Loc::Home(".claude/settings.json")],
            format: Format::Json,
            takes_effect: TakesEffect::Immediately,
            // **`settings.local.json` 优先级更高。**cc-switch #6828 栽在这里
            shadowed_by: &[Loc::Home(".claude/settings.local.json")],
            costs: &[
                (
                    code!("adopt.cost.claude_code.remote_control"),
                    "Remote Control and voice input do not work when the endpoint is not an official domain.",
                ),
                (
                    code!("adopt.cost.claude_code.mcp_tool_search"),
                    "MCP tool search is off by default.",
                ),
                (
                    code!("adopt.cost.claude_code.welcome_screen"),
                    "Claude Code may show its welcome screen once; closing it is enough.",
                ),
            ],
            verified: Verified::FieldsOnly,
            marker: &[Loc::Home(".claude")],
            process: &["claude"],
            env_vars: &[
                "ANTHROPIC_BASE_URL",
                "ANTHROPIC_AUTH_TOKEN",
                "ANTHROPIC_API_KEY",
                "ANTHROPIC_MODEL",
            ],
            // `env` 块会盖住 shell 里的 export
            key_elsewhere: None,
            writes_models: false,
            reloads: false,
            config_beats_env: true,
            custom_config: None,
        },
        // **不叫「Codex CLI」。**`~/.codex/config.toml` 是一份配置、两个
        // 前端：命令行的 codex，和 ChatGPT 桌面版内置的那一个
        // （macOS 上是 `ChatGPT.app/Contents/Resources/codex`，同一个二进制；
        // Windows 和 Linux 上也有这个桌面版）。桌面版
        // 启动 app-server 时不带任何 provider 覆盖，`model_provider` 完全
        // 由这个文件决定 —— 只装了桌面版的用户看到「Codex CLI」，会以为
        // 在说一个他没装的东西。
        Client {
            id: "codex",
            name: "Codex",
            config: &[Loc::Home(".codex/config.toml")],
            format: Format::Toml,
            // **读环境变量的，必须关掉终端重开**
            takes_effect: TakesEffect::OnRestart,
            // 项目级的 .codex/config.toml 会忽略 model_provider，
            // 所以它不构成遮蔽 —— 但它确实存在，值得在诊断里提一句
            shadowed_by: &[],
            costs: &[
                // 接管这个文件顺带接管了桌面版，**这件事要在确认之前说**
                (
                    code!("adopt.cost.codex.chatgpt_desktop"),
                    "The ChatGPT desktop app reads the same configuration file, so its local Codex sessions go through the gateway as well; the app has to be restarted for that to take effect.",
                ),
                // 账号身份恒为空（见 [`CODEX_DETAIL_MODE`]），桌面版里要 ChatGPT 账号的都用不了
                (
                    code!("adopt.cost.codex.account_features"),
                    "In the ChatGPT desktop app, Codex features that require a ChatGPT account, such as the work browser, are unavailable while connected.",
                ),
                (
                    code!("adopt.cost.codex.reopen_terminal"),
                    "The terminal has to be reopened afterwards.",
                ),
                // **会话按 provider 分开。**Codex 的会话列表只列当前 provider
                // 的会话，恢复会话时又照会话记下的 provider 来（TUI 0.145
                // 以后、桌面版）。于是接管前的会话从列表里消失，按 ID 打开
                // 时还直连 OpenAI、绕过网关；还原之后反过来，接管期间的
                // 会话消失 —— 这一头靠还原时留下的影子 OpenAI 兜住（见
                // [`leaves_behind`]），打得开，只是直连
                (
                    code!("adopt.cost.codex.sessions_split"),
                    "Sessions started before and after connecting Codex are listed separately.",
                ),
                (
                    code!("adopt.cost.codex.resume_through_gateway"),
                    "To continue an earlier session through the gateway, run codex resume <session ID> -c model_provider=thinkwatch.",
                ),
                (
                    code!("adopt.cost.codex.sessions_after_restore"),
                    "After a restore, sessions started while connected can still be opened; they then go straight to OpenAI.",
                ),
            ],
            verified: Verified::Measured,
            marker: &[Loc::Home(".codex")],
            process: &["codex"],
            // **没有 `OPENAI_BASE_URL`**：Codex 2026-04 起不再读它（openai/codex 4b8bab6，
            // 换成了 config.toml 里的 `openai_base_url`）。shell 里还 export 着它的用户，
            // 诊断再说「这一行盖住了接管写的值」就是误报
            env_vars: &["OPENAI_API_KEY", "CODEX_HOME"],
            key_elsewhere: None,
            writes_models: false,
            reloads: false,
            config_beats_env: false,
            custom_config: None,
        },
        Client {
            id: "opencode",
            name: "opencode",
            config: crate::paths::OPENCODE_CONFIGS,
            format: Format::Json,
            // v1 只在启动时读一次；v2 自己重载，见 [`Client::here`]
            takes_effect: TakesEffect::OnRestart,
            shadowed_by: &[],
            costs: &[(
                code!("adopt.cost.opencode.restart"),
                "opencode has to be restarted afterwards.",
            )],
            // v1.18.32 和 v2.0.16 都用一个本地的假网关实跑过：接管写出的配置两个
            // 版本都选得到模型，请求带着这把密钥落在 `POST /v1/chat/completions`
            verified: Verified::Measured,
            marker: &[Loc::XdgConfig("opencode"), Loc::XdgData("opencode")],
            process: &["opencode"],
            env_vars: &["OPENAI_API_KEY", "OPENAI_BASE_URL"],
            key_elsewhere: None,
            writes_models: true,
            reloads: false,
            config_beats_env: false,
            custom_config: None,
        },
        Client {
            id: "zed",
            name: "Zed",
            config: &[crate::paths::ZED_SETTINGS],
            format: Format::Json,
            takes_effect: TakesEffect::Immediately,
            shadowed_by: &[],
            // **只算部分接管**：Zed 的密钥走它自己的凭据存储，不在
            // settings.json 里，我们写不进去。
            costs: &[(
                code!("adopt.cost.zed.key_store"),
                "Zed keeps its key outside the configuration file, so it has to be filled in once in Zed's settings.",
            )],
            verified: Verified::FieldsOnly,
            marker: &[crate::paths::ZED_DIR],
            process: &[ZED_PROCESS],
            env_vars: &[],
            key_elsewhere: Some((
                code!("adopt.manual.zed.key"),
                "Then enter the key in Zed's settings, under the ThinkWatch provider.",
            )),
            writes_models: false,
            reloads: false,
            config_beats_env: false,
            custom_config: None,
        },
        Client {
            id: "aider",
            name: "Aider",
            config: &[Loc::Home(".aider.conf.yml")],
            format: Format::Yaml,
            takes_effect: TakesEffect::OnRestart,
            // **三层查找，后面的覆盖前面的**（home → 仓库根 → cwd）。
            // 我们只写 home 那一份，所以项目里的会盖住它
            shadowed_by: &[],
            costs: &[
                (
                    code!("adopt.cost.aider.lookup_order"),
                    "Aider reads the home directory, then the Git project root, then the current directory, and each one overrides the last; only the home directory is changed here.",
                ),
                (
                    code!("adopt.cost.aider.restart"),
                    "Aider has to be restarted afterwards.",
                ),
            ],
            verified: Verified::FieldsOnly,
            // 没接管过的用户本来就没有这个文件，所以它自己就是那个痕迹
            marker: &[
                Loc::Home(".aider.conf.yml"),
                Loc::Home(".aider.model.settings.yml"),
            ],
            process: &["aider"],
            env_vars: &["OPENAI_API_BASE", "OPENAI_API_KEY"],
            key_elsewhere: None,
            writes_models: false,
            reloads: false,
            config_beats_env: false,
            custom_config: None,
        },
        // DeepSeek Harness。网页版（`dsh web`）、桌面版、headless 三种入口读的是
        // 同一个家目录，所以接管一次三个都走网关。
        //
        // **写家目录这一层补丁，不写 `DEEPSEEK_BASE_URL`**：那个变量优先级最低，
        // 还会连带改掉 DeepSeek 账号登录那条线路。**也不动 `DEEPSEEK_API_KEY`**：
        // 联网搜索拿它直连 api.deepseek.com，不跟 baseURL 走。密钥用我们自己的
        // 引用名 `THINKWATCH_API_KEY`，写进它的凭据文件（见 [`also`]）。
        Client {
            id: "dsh",
            name: "DeepSeek Harness",
            config: &[crate::paths::DSH_PATCH],
            format: Format::Rows,
            // 补丁文件和凭据文件一变它就重新加载
            takes_effect: TakesEffect::Immediately,
            // 0.1.5 的设置页写的 `settings.yaml` 压过补丁层。**只有它写了
            // `llm-deepseek.baseURL` 才算盖住**，见 [`Client::live_shadows`]；
            // profile 那一层同 id 的行被家目录这一层压着，不算
            shadowed_by: &[crate::paths::DSH_SETTINGS],
            costs: &[
                (
                    code!("adopt.cost.dsh.every_entry"),
                    "The web app, the desktop app and headless runs all go through the gateway, without a restart.",
                ),
                // 桌面版能用 DeepSeek 账号登录：那条线路是另一行插件（`llm-deepseek-account`），
                // 令牌只交给 DeepSeek 自己的地址（`resolveToken` 认目的地），改不到网关上来
                (
                    code!("adopt.cost.dsh.account_direct"),
                    "Models used through a DeepSeek account signed in to the desktop app go straight to api.deepseek.com and do not pass through the gateway.",
                ),
                (
                    code!("adopt.cost.dsh.web_search"),
                    "Web search still goes straight to DeepSeek rather than through the gateway.",
                ),
                (
                    code!("adopt.cost.dsh.settings_page"),
                    "While this is in place, the llm-deepseek entry cannot be changed from the settings page of DeepSeek Harness.",
                ),
                (
                    code!("adopt.cost.dsh.models"),
                    "DeepSeek Harness asks for deepseek-flash, deepseek-v4-pro and deepseek-v4-flash; a route has to send these names to a DeepSeek upstream or rewrite them for another one.",
                ),
            ],
            verified: Verified::FieldsOnly,
            // 桌面版装好、还没打开过时家目录还不在：那时认它的应用本身，见
            // [`Client::installed`]
            marker: &[crate::paths::DSH_DIR],
            process: &["dsh"],
            // 继承下来的环境变量压过凭据文件：shell 里 export 了同名的，
            // 写进凭据文件的那把就不用了
            env_vars: &["THINKWATCH_API_KEY"],
            key_elsewhere: None,
            writes_models: false,
            reloads: false,
            config_beats_env: false,
            custom_config: None,
        },
        // Pi（earendil-works/pi，原来的 badlogic/pi-mono）。写的是 `models.json` 里一个
        // 自己的 provider 和模型清单，见 `crate::pi`。
        //
        // 字段名照 Pi 0.99.2 的源码（`model-config.ts` 的 schema、`provider-composer.ts`
        // 的 `modelFromJson`），没有在本机实跑过
        Client {
            id: "pi",
            name: "Pi",
            config: &[crate::paths::PI_MODELS],
            format: Format::Json,
            // 打开 /model 就重读 models.json（`model-runtime.ts` 的 `refresh`），跑着的 Pi
            // 不用重启
            takes_effect: TakesEffect::Immediately,
            shadowed_by: &[],
            // **默认模型不动**（见 `crate::pi`）：接管之后它还用原来那个，要说清去哪儿选
            costs: &[(
                code!("adopt.cost.pi.default_model"),
                "The default model stays as it is; ThinkWatch models are chosen in /model, where Ctrl+S makes one the default.",
            )],
            verified: Verified::FieldsOnly,
            marker: &[crate::paths::PI_DIR],
            // npm 装的 Pi 进程名就是 node，认不出它；它自己重读配置（`reloads`），诊断用不着
            // 这一项
            process: &[],
            // 它把整个配置目录挪走：shell 里 export 了它，Pi 读的就不是这里写的那一份
            env_vars: &["PI_CODING_AGENT_DIR"],
            key_elsewhere: None,
            writes_models: true,
            reloads: true,
            config_beats_env: false,
            custom_config: None,
        },
        Client {
            id: "minimax-code",
            name: "MiniMax Code",
            config: &[crate::paths::MINIMAX_CONFIG],
            format: Format::Yaml,
            takes_effect: TakesEffect::OnRestart,
            shadowed_by: &[],
            costs: &[(
                code!("adopt.cost.minimax_code.default_model"),
                "The default model stays as it is. Choose ThinkWatch or run mcode -m thinkwatch/<model-id>. Only the profile shown here is changed. For --profile, select its config.yaml first. Agent features may still require MiniMax sign-in.",
            )],
            verified: Verified::Measured,
            marker: &[
                crate::paths::MINIMAX_DIR,
                Loc::Home(".minimax-code/bin/mcode"),
                Loc::Home(".minimax-code/bin/mcode.cmd"),
            ],
            process: &["mcode"],
            env_vars: &[],
            key_elsewhere: None,
            writes_models: true,
            reloads: false,
            config_beats_env: false,
            custom_config: None,
        },
        // oh-my-pi（`omp`，can1357/oh-my-pi），Pi 的分支：同样的 provider 写法，换成了
        // YAML 的 `models.yml`，而且必须写明 `auth: apiKey`（见 `crate::pi::edits`）。
        //
        // 字段名照它的源码（`models-config-schema-bundle.ts`、`custom-models.ts`）和
        // docs/models.md，没有在本机实跑过
        Client {
            id: "omp",
            name: "oh-my-pi",
            config: crate::paths::OMP_MODELS,
            format: Format::Yaml,
            // 模型选择器打开时，models.yml 改过就重读（`model-picker.ts` 的
            // `refreshIfStale`）
            takes_effect: TakesEffect::Immediately,
            shadowed_by: &[],
            costs: &[(
                code!("adopt.cost.omp.default_model"),
                "The default model stays as it is; ThinkWatch models are chosen in /model, where assigning the default role makes one the default.",
            )],
            verified: Verified::FieldsOnly,
            marker: &[crate::paths::OMP_DIR],
            process: &["omp"],
            // 这几个都换它读的目录：前两个挪整个配置目录，后两个选一个具名 profile
            // （`~/.omp/profiles/<名>/agent`）
            env_vars: &[
                "PI_CODING_AGENT_DIR",
                "PI_CONFIG_DIR",
                "OMP_PROFILE",
                "PI_PROFILE",
            ],
            key_elsewhere: None,
            writes_models: true,
            reloads: true,
            config_beats_env: false,
            custom_config: None,
        },
        // Grok Build（xAI）。网关的每个模型在 config.toml 里各写一张表，每张都带自己的密钥，
        // 见 `crate::grok`；MCP server 也在这一份里
        Client {
            id: "grok-build",
            name: "Grok Build",
            config: &[crate::paths::GROK_CONFIG],
            format: Format::Toml,
            // 它盯着 config.toml：模型表和默认模型一改就重新读，不用重启
            takes_effect: TakesEffect::Immediately,
            // 项目里的 `.grok/config.toml` 只管 MCP、插件和权限，模型只从家目录这一份读；压过
            // 它的是组织下发的 `requirements.toml`，**写了模型那几节才算**（`live_shadows`）
            shadowed_by: &[Loc::GrokHome("requirements.toml")],
            costs: &[
                (
                    code!("adopt.cost.grok_build.builtin_models"),
                    "Grok's built-in models stay in the model picker and still connect to xAI directly; the gateway's models are listed as thinkwatch/<model>.",
                ),
                // 这几样各有自己的模型设置，默认是 xAI 的内置模型
                (
                    code!("adopt.cost.grok_build.helper_models"),
                    "Web search, image descriptions, session titles and prompt suggestions still use Grok's built-in models, which connect to xAI directly.",
                ),
                (
                    code!("adopt.cost.grok_build.campaigns"),
                    "Grok's remote campaigns, which can change the default model, are turned off while this is in place.",
                ),
            ],
            verified: Verified::FieldsOnly,
            marker: &[crate::paths::GROK_DIR],
            // 官方安装脚本放在 `$GROK_HOME/bin/grok`
            process: &["grok"],
            // 每张表自己的 `api_key` 压过 `XAI_API_KEY`，那个变量不用查。这两个盖得住：
            // `GROK_DEFAULT_MODEL` 压过 `[models] default`，`GROK_HOME` 换掉的是整个家目录
            env_vars: &["GROK_DEFAULT_MODEL", "GROK_HOME"],
            key_elsewhere: None,
            writes_models: true,
            reloads: true,
            config_beats_env: false,
            custom_config: None,
        },
        // Qwen Code（阿里 Qwen，Gemini CLI 的分支）。网关的模型写成它自己的一组 provider，
        // 密钥经 `settings.env` 交给它，见 `crate::qwen`；MCP server 和钩子也在这一份里
        Client {
            id: "qwen-code",
            name: "Qwen Code",
            config: &[crate::paths::QWEN_SETTINGS],
            format: Format::Json,
            // `settings.env` 和 `providerProtocol` 只在启动时读
            takes_effect: TakesEffect::OnRestart,
            // 项目里的 `.qwen/settings.json` 压过它（诊断里的「项目级配置」那一条）；机器级的
            // 系统设置也压过它，那是组织管的
            shadowed_by: &[],
            costs: &[
                (
                    code!("adopt.cost.qwen_code.restart"),
                    "Qwen Code has to be restarted afterwards.",
                ),
                (
                    code!("adopt.cost.qwen_code.version"),
                    "This needs Qwen Code 0.19.3 or later; earlier versions ignore the gateway's models.",
                ),
                (
                    code!("adopt.cost.qwen_code.other_models"),
                    "Models set separately for fast replies, vision, compaction and similar tasks keep their own providers.",
                ),
                // 它连 http 的地址也走代理，只有 NO_PROXY 里写了的才直连
                (
                    code!("adopt.cost.qwen_code.proxy"),
                    "When Qwen Code uses a proxy, the gateway address has to be listed in NO_PROXY, or requests to the gateway go through the proxy.",
                ),
            ],
            verified: Verified::FieldsOnly,
            marker: &[crate::paths::QWEN_DIR],
            // 跑起来的进程是 node，认不出是它（诊断里如实说查不了）
            process: &[],
            // `QWEN_HOME` 换掉整个目录；shell 里 export 了同名的密钥变量，`settings.env` 里那一个
            // 就不用了（它优先级最低）
            env_vars: &["QWEN_HOME", crate::qwen::KEY_ENV],
            key_elsewhere: None,
            writes_models: true,
            reloads: false,
            config_beats_env: false,
            custom_config: None,
        },
        // Hermes Agent（Nous Research）。`model` 那一节换成指向网关的自定义 provider，见
        // `crate::hermes`；MCP server 和钩子也在这一份 config.yaml 里。只改默认的 profile
        Client {
            id: "hermes-agent",
            name: "Hermes Agent",
            config: &[crate::paths::HERMES_CONFIG],
            format: Format::Yaml,
            // 命令行的会话启动时就定下了 provider 和模型；消息网关每条消息重读，见下面的代价
            takes_effect: TakesEffect::OnRestart,
            // 家目录里的 `.env` 压过 shell 里 export 的变量，其中的 `CUSTOM_BASE_URL` 又压过
            // `model.base_url`：**写了它才算盖住**（`live_shadows`）
            shadowed_by: &[Loc::HermesHome(".env")],
            costs: &[
                (
                    code!("adopt.cost.hermes_agent.restart"),
                    "Hermes Agent sessions that are already open keep their provider until they are restarted; the messaging gateway picks up the change with the next message.",
                ),
                // 它起来时还会拿 GET 问几个本机模型服务的路径（`/api/tags`、`/version` …），看网关
                // 是不是 Ollama、LM Studio：core 0.57.1 起网关就地回 404，不转发、不记录，用不着说
            ],
            verified: Verified::FieldsOnly,
            marker: &[crate::paths::HERMES_DIR],
            // 跑起来的进程是 python3，认不出是它（诊断里如实说查不了）
            process: &[],
            // `HERMES_HOME` 换掉整个目录；`CUSTOM_BASE_URL` 压过 `model.base_url`
            env_vars: &["HERMES_HOME", "CUSTOM_BASE_URL"],
            key_elsewhere: None,
            // 只写一个默认模型，清单变了不提示更新（它自己会问网关要清单）
            writes_models: false,
            reloads: false,
            config_beats_env: false,
            custom_config: None,
        },
        // 官方的「第三方推理」模式。**一次改四个文件**，写哪几个、为什么，见
        // `crate::desktop`；这里的 `config` 是其中的主文件，我们在它配置库里的那一份。
        Client {
            id: crate::desktop::ID,
            name: "Claude Desktop",
            config: &[crate::desktop::PROFILE],
            format: Format::Json,
            takes_effect: TakesEffect::OnRestart,
            shadowed_by: &[],
            // **第一条要是「完全退出再打开」**：还原时也拿它说（`desktop::restart_note`）
            costs: &[
                (
                    code!("adopt.cost.claude_desktop.restart"),
                    "Claude Desktop has to be quit completely and opened again.",
                ),
                (
                    code!("adopt.cost.claude_desktop.sign_in"),
                    "If the sign-in page appears when it opens, choose to continue with the gateway there; this happens only once.",
                ),
                (
                    code!("adopt.cost.claude_desktop.separate_history"),
                    "Conversations in this mode are kept apart from the existing ones.",
                ),
                (
                    code!("adopt.cost.claude_desktop.web_search"),
                    "Web search does not work through the gateway and needs its own setup.",
                ),
            ],
            // Linux 版的路径照官方文档，同样没有实跑过
            verified: Verified::FieldsOnly,
            marker: &[
                crate::desktop::FIRST_PARTY_DIR,
                crate::desktop::THIRD_PARTY_DIR,
            ],
            // macOS 上是 `Claude.app/Contents/MacOS/Claude`，Windows 上是 `Claude.exe`。
            // **大写开头**：进程名比较分大小写，小写的 `claude` 是 Claude Code
            process: &["Claude"],
            env_vars: &[],
            key_elsewhere: None,
            // 模型清单也写进它的配置，但只挑它认的那几个（`crate::desktop`），清单
            // 变了不提示更新：重新接管一次就是新的
            writes_models: false,
            reloads: false,
            // 不读环境变量
            config_beats_env: true,
            custom_config: None,
        },
    ]
}

/// 同一次接管还要写的另一份文件。
#[derive(Debug, Clone, Copy)]
pub struct Also {
    pub config: Loc,
    pub format: Format,
    /// 这几个顶层键底下全是密钥：界面上的 diff 整段打码
    pub secret_roots: &'static [&'static str],
}

/// 这个客户端的密钥不在主配置里、要另写一份文件时，是哪一份。只有 dsh 是这样：
/// 补丁里只写引用名，值在它的凭据文件里。
pub fn also(client: &Client) -> Option<Also> {
    match client.id {
        "dsh" => Some(Also {
            config: crate::paths::DSH_CREDENTIALS,
            format: Format::Yaml,
            secret_roots: &["refs", "records"],
        }),
        _ => None,
    }
}

/// dsh 补丁里写的密钥引用名，凭据文件 `refs` 底下的那个键。
pub const DSH_KEY_REF: &str = "THINKWATCH_API_KEY";

/// 接管时 [`also`] 那份文件要写的字段。
pub fn also_edits(client: &Client, gw: &Gateway) -> Vec<Edit> {
    match client.id {
        "dsh" => {
            // `version: 1` 是这个文件的格式标记，没有它 dsh 拒绝整个文件；
            // 已经是 1 的话这一项什么都不改
            let mut v = vec![e(&["version"], Val::Num("1".into()))];
            if let Some(k) = &gw.key {
                v.push(secret(&["refs", DSH_KEY_REF], Val::s(k)));
            }
            v
        }
        _ => Vec::new(),
    }
}

/// 接管不了、只能给指引的。
///
/// **不假装能接管。**Cursor 没有可写的配置文件，而且即使手动改了，
/// Tab 补全和 inline edit 仍然走它自己的后端 —— 显示成「已接管」会让
/// 用户以为所有流量都在我们这儿。
pub struct ManualOnly {
    /// 为它生成专用密钥时用的标识：`cursor` / `continue` / `antigravity-cli`
    pub id: &'static str,
    pub name: &'static str,
    /// 手动配置的几步，每步「码，英文原句」。
    ///
    /// **地址和密钥不写进句子。**以前是一整句带着地址的话，用户得从句子里
    /// 抠出一段 URL；现在两样东西各在界面上有自己的复制按钮，句子只说
    /// 「填到哪儿」。
    steps: &'static [(&'static str, &'static str)],
    /// 填带 `/v1` 的地址还是不带的
    v1: bool,
    /// 提醒，「码，英文原句」。**码也可以按平台分** —— 两个平台说的不是
    /// 一句话时，用各自的码，界面才能各翻各的
    caveat: (&'static str, &'static str),
}

impl ManualOnly {
    /// 手动配置的几步
    pub fn steps(&self) -> Vec<Msg> {
        self.steps
            .iter()
            .map(|(code, text)| Msg {
                code: code.to_string(),
                args: BTreeMap::new(),
                text: text.to_string(),
            })
            .collect()
    }

    /// 要填的网关地址，这个客户端要的写法
    pub fn endpoint(&self, gw: &Gateway) -> String {
        if self.v1 {
            gw.v1()
        } else {
            gw.base.trim_end_matches('/').to_string()
        }
    }

    /// 接管不了的那一句提醒。**必须和步骤一起给** —— 只说怎么配、不说
    /// 配完还漏什么，等于说了假话
    pub fn caveat(&self) -> Msg {
        let (code, text) = self.caveat;
        Msg {
            code: code.to_string(),
            args: BTreeMap::new(),
            text: text.to_string(),
        }
    }
}

pub fn manual_only() -> Vec<ManualOnly> {
    vec![
        ManualOnly {
            id: "cursor",
            name: "Cursor",
            steps: &[
                (
                    code!("adopt.manual.cursor.open"),
                    "In Cursor, open Settings → Models.",
                ),
                (
                    code!("adopt.manual.cursor.base"),
                    "Turn on Override OpenAI Base URL and enter the gateway address.",
                ),
                (
                    code!("adopt.manual.cursor.key"),
                    "Enter the key as the OpenAI API Key, then click Verify.",
                ),
            ],
            v1: true,
            caveat: (
                code!("adopt.manual.cursor.caveat"),
                "Tab completion and inline edit still go to Cursor's own service rather than the gateway, so only part of Cursor is covered.",
            ),
        },
        ManualOnly {
            id: "continue",
            name: "Continue",
            steps: &[
                #[cfg(not(windows))]
                (
                    code!("adopt.manual.continue.open"),
                    "Open ~/.continue/config.yaml.",
                ),
                #[cfg(windows)]
                (
                    code!("adopt.manual.continue.open_windows"),
                    r"Open %USERPROFILE%\.continue\config.yaml.",
                ),
                (
                    code!("adopt.manual.continue.entry"),
                    "Add an entry to the models list with provider set to openai, apiBase set to the gateway address and apiKey set to the key.",
                ),
            ],
            v1: true,
            // **接管它要往一个 YAML 列表里插一个新条目**，那是结构性
            // 改写，不是替换一个标量。我们的 YAML 补丁只做后者
            // （见 crate::yaml 开头那段）。宁可少接管一个客户端，也不
            // 要写一段我们自己没把握的结构。
            caveat: (
                code!("adopt.manual.continue.caveat"),
                "This needs a new entry in the models list, which is not written automatically; follow the steps above.",
            ),
        },
        ManualOnly {
            id: "antigravity-cli",
            name: "Antigravity CLI",
            // **只有 API key 模式能换接口地址**（agy 1.1.13 起）：settings.json
            // 里的 `modelProvider` 选中 Gemini API，地址和密钥只认环境变量 ——
            // `.env` 不读，`GOOGLE_API_KEY` 不认。写了 modelProvider 却没有
            // `GEMINI_API_KEY`，agy 启动就退出，所以两半必须一起做，不能只替
            // 用户改那一个 JSON 字段。
            //
            // **Windows 上没有 shell 配置文件可 export**：用户级环境变量用 setx
            // 写，写完只对之后打开的终端生效。两个平台各用各的码
            #[cfg(not(windows))]
            steps: &[
                (
                    code!("adopt.manual.antigravity_cli.export"),
                    "In the shell configuration, export GOOGLE_GEMINI_BASE_URL set to the gateway address and GEMINI_API_KEY set to the key.",
                ),
                (
                    code!("adopt.manual.antigravity_cli.provider"),
                    r#"In ~/.gemini/antigravity-cli/settings.json, add "modelProvider": "gemini"."#,
                ),
                (
                    code!("adopt.manual.antigravity_cli.reopen"),
                    "Then reopen the terminal.",
                ),
            ],
            #[cfg(windows)]
            steps: &[
                (
                    code!("adopt.manual.antigravity_cli.setx"),
                    "In a terminal, run setx GOOGLE_GEMINI_BASE_URL followed by the gateway address, and setx GEMINI_API_KEY followed by the key.",
                ),
                (
                    code!("adopt.manual.antigravity_cli.provider_windows"),
                    r#"In %USERPROFILE%\.gemini\antigravity-cli\settings.json, add "modelProvider": "gemini"."#,
                ),
                (
                    code!("adopt.manual.antigravity_cli.reopen"),
                    "Then reopen the terminal.",
                ),
            ],
            // 它自己拼 `/v1beta/models/{model}:streamGenerateContent`
            v1: false,
            // 两件事用户配完才会撞上：额度的来源换了；模型名只能是它
            // 自带目录里的 Gemini 模型，要用别家的只能靠路由改写
            caveat: (
                code!("adopt.manual.antigravity_cli.caveat"),
                "Once set, agy no longer uses the quota of the Google account. agy sends Gemini model names, so using another provider's models takes a routing rule that rewrites the model name.",
            ),
        },
    ]
}

/// 接管这个客户端要写哪些字段。
pub fn edits(client: &Client, gw: &Gateway) -> Vec<Edit> {
    match client.id {
        // 统一写 `ANTHROPIC_AUTH_TOKEN` 而不是 `ANTHROPIC_API_KEY`：
        // 后者在交互模式下要用户去 /config 点一次确认，**被拒绝是静默
        // 忽略的** —— 接管会看起来「没生效」却查不出原因。
        "claude-code" => {
            let mut v = vec![
                e(&["env", "ANTHROPIC_BASE_URL"], Val::s(&gw.base)),
                // 不设它，Claude Code 根本不会来问我们的 /v1/models
                e(
                    &["env", "CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY"],
                    Val::s("1"),
                ),
            ];
            if let Some(k) = &gw.key {
                v.push(secret(&["env", "ANTHROPIC_AUTH_TOKEN"], Val::s(k)));
            }
            v
        }
        // 下面这几个字段名是从 codex 0.139.0 的 ModelProviderInfo 里读出来
        // 的，并且用一个本地嗅探器实跑验证过：请求真的落在
        // `POST /v1/responses`，`http_headers` 原样送达，
        // `experimental_bearer_token` 变成 `Authorization: Bearer`。
        //
        // The native remote catalog uses a separate endpoint: /v1/models keeps
        // its standard OpenAI shape. Configure discovery once; later model and
        // alias changes come from the live gateway, not config rewrites.
        "codex" => {
            let p = |k: &str| {
                vec![
                    "model_providers".to_string(),
                    PROVIDER_ID.to_string(),
                    k.to_string(),
                ]
            };
            let mut v = vec![
                Edit {
                    path: vec!["model_provider".into()],
                    value: Val::s(PROVIDER_ID),
                    secret: false,
                },
                Edit {
                    path: p("name"),
                    value: Val::s("ThinkWatch"),
                    secret: false,
                },
                Edit {
                    path: p("base_url"),
                    value: Val::s(gw.v1()),
                    secret: false,
                },
                Edit {
                    path: p("model_catalog_url"),
                    value: Val::s(format!("{}/codex/models", gw.base.trim_end_matches('/'))),
                    secret: false,
                },
                e(&["features", "api_key_model_discovery"], Val::Bool(true)),
                e(&["model_catalog_json"], Val::Null),
                e(&["model_providers", PROVIDER_ID, "env_key"], Val::Null),
                // `wire_api = "chat"` 已经被上游移除，只剩 responses
                Edit {
                    path: p("wire_api"),
                    value: Val::s("responses"),
                    secret: false,
                },
                // **这两个要明写成 false**，哪怕它们本来就默认 false：还原
                // 之后这一段会变成「影子 OpenAI」（见 [`leaves_behind`]），
                // 里面这两项是 true。再次接管时不改回来，没配密钥的网关会
                // 收到用户自己的 OpenAI 密钥或 ChatGPT 令牌，还会先被
                // WebSocket 敲一遍门。
                Edit {
                    path: p("requires_openai_auth"),
                    value: Val::Bool(false),
                    secret: false,
                },
                Edit {
                    path: p("supports_websockets"),
                    value: Val::Bool(false),
                    secret: false,
                },
                // **不写 `env_key`。**实测：不配任何密钥它也照发请求；
                // 而 env_key 指向一个没 export 的变量反而会让它起不来。
                Edit {
                    path: p("http_headers"),
                    value: Val::Obj(vec![("X-ThinkWatch-Client".into(), Val::s("codex"))]),
                    secret: false,
                },
            ];
            // API-key discovery needs an API key, even on a gateway that does
            // not require authentication. A sentinel avoids falling back to
            // the user's OpenAI credentials and enables remote discovery.
            v.push(Edit {
                path: p("experimental_bearer_token"),
                value: Val::s(gw.key.as_deref().unwrap_or(NO_KEY)),
                // The field's original value can still be a real credential.
                // Keep it out of sidecars even when writing the sentinel.
                secret: true,
            });
            v
        }
        // 写 v1 的写法：v1 和 v2 都认。已经有原生那一条的见 [`edits_for`]
        "opencode" => crate::opencode::edits(gw, crate::opencode::Shape::V1),
        // 密钥不在这里 —— Zed 走它自己的凭据存储，所以这条只写端点
        "zed" => vec![e(
            &[
                "language_models",
                "openai_compatible",
                "ThinkWatch",
                "api_url",
            ],
            Val::s(gw.v1()),
        )],
        // 官方文档 configuration 一页的键。地址**不带 `/v1`**，它自己拼
        // `/v1/messages`。模型列表不在这里 —— 要先问过网关，见 `desktop::plan_adopt`。
        //
        // 鉴权用 `x-api-key`：网关按钥匙放的位置认方言，放在这里就是
        // Anthropic，和它说的正是同一种（放在 Bearer 里会被当成 OpenAI 系）。
        "claude-desktop" => {
            let mut v = vec![
                e(&["inferenceProvider"], Val::s("gateway")),
                e(&["inferenceGatewayBaseUrl"], Val::s(&gw.base)),
            ];
            if let Some(k) = &gw.key {
                v.push(e(&["inferenceGatewayAuthScheme"], Val::s("x-api-key")));
                v.push(secret(&["inferenceGatewayApiKey"], Val::s(k)));
            }
            // 不写的话 Chat 标签默认是关的
            v.push(e(&["chatTabEnabled"], Val::Bool(true)));
            v
        }
        "aider" => {
            let mut v = vec![e(&["openai-api-base"], Val::s(gw.v1()))];
            if let Some(k) = &gw.key {
                v.push(secret(&["openai-api-key"], Val::s(k)));
            }
            v
        }
        // 家目录这一层补丁里 `llm-deepseek` 那一行的 config。0.1.7 发 Anthropic
        // Messages，打 `{baseURL}/v1/messages`（baseURL 已经以 /v1 结尾就不再补）；
        // 0.1.5 发 Chat Completions，打 `{baseURL}/chat/completions`。带 /v1 的
        // 地址两代都对
        "dsh" => vec![
            e(&["llm-deepseek", "config", "baseURL"], Val::s(gw.v1())),
            e(
                &["llm-deepseek", "config", "apiKeyEnv"],
                Val::s(DSH_KEY_REF),
            ),
        ],
        // 一个自己的 provider 加上模型清单，每个模型挑它本家的 API。见 `crate::pi`
        "pi" => crate::pi::edits(gw, crate::pi::Flavor::Pi),
        "minimax-code" => crate::minimax::edits(gw),
        "omp" => crate::pi::edits(gw, crate::pi::Flavor::Omp),
        // 每个模型一张表。手动配置那一页要照着写：网关还一个模型都没列出来时，拿一个
        // 占位的模型名写出一张样子给人看；接管只写真有的模型，见 [`edits_for`]
        "grok-build" => crate::grok::fields(&with_some_model(gw)),
        // 同上：没有模型时拿占位的模型名写出样子
        "qwen-code" => crate::qwen::edits(&with_some_model(gw), ""),
        "hermes-agent" => crate::hermes::edits(&with_some_model(gw), ""),
        _ => Vec::new(),
    }
}

/// 一份配置里用户自己的凭据（别家的 API key、令牌）：画 diff 之前要盖住，界面上画的是整份
/// 文件。MCP server 的环境变量和请求头另算（[`crate::mcp::server_secrets`]）。认不出的格式、
/// 解析不了的文件当没有
pub fn credential_values(client: &str, text: &str) -> Vec<String> {
    match client {
        // `/setup-bedrock` 写在 `env` 里的 Bedrock API key、访问密钥，别家的 API key
        "claude-code" => crate::cloud::env_secrets(text),
        "grok-build" => crate::grok::secrets(text),
        "qwen-code" => crate::qwen::secrets(text),
        "hermes-agent" => crate::hermes::secrets(text),
        _ => Vec::new(),
    }
}

/// 手动配置那一页要写出样子：网关还没有模型时，换成一个占位的模型名
fn with_some_model(gw: &Gateway) -> Gateway {
    let mut g = gw.clone();
    if g.models.is_empty() {
        g.models = vec![ModelCard::named(MODEL_PLACEHOLDER)];
    }
    g
}

/// 要从网关的模型清单里挑一个当默认模型的客户端：接管之前先问网关，一个模型都没有就什么
/// 都不写（写一个网关服务不了的模型名进去，每个请求都会失败）
pub fn picks_model(c: &Client) -> bool {
    matches!(c.id, "grok-build" | "qwen-code" | "hermes-agent")
}

/// 手动配置的字段里，网关还没有模型时代替模型名的那一段
pub const MODEL_PLACEHOLDER: &str = "<model>";

/// 接管这个客户端要写哪些字段，按它配置此刻的样子。
///
/// opencode 看样子：文件里已经有一条 v2 原生的 `providers.thinkwatch` 时，改那一条 ——
/// v1 写法的那一条会被它整条盖掉。Grok Build 看此刻选着哪个模型，好挑默认模型。
/// Codex 看 ChatGPT 桌面版的显示方式（[`CODEX_DETAIL_MODE`]）。
pub fn edits_for(client: &Client, gw: &Gateway, current: &str) -> Vec<Edit> {
    match client.id {
        "opencode" => crate::opencode::edits(gw, crate::opencode::shape_in(current)),
        "grok-build" => crate::grok::edits(gw, current),
        "qwen-code" => crate::qwen::edits(gw, current),
        "hermes-agent" => crate::hermes::edits(gw, current),
        "codex" => {
            let mut v = edits(client, gw);
            // The selected default profile overrides root fields. Keep inactive
            // profiles intact and restore these few fields on disconnect.
            if let Ok(Some(Val::Str(profile))) = crate::toml::get(current, &["profile"]) {
                let p = |field: &str| vec!["profiles".into(), profile.clone(), field.into()];
                v.push(Edit {
                    path: p("model_provider"),
                    value: Val::s(PROVIDER_ID),
                    secret: false,
                });
                v.push(Edit {
                    path: p("model_catalog_json"),
                    value: Val::Null,
                    secret: false,
                });
                v.push(Edit {
                    path: vec![
                        "profiles".into(),
                        profile,
                        "features".into(),
                        "api_key_model_discovery".into(),
                    ],
                    value: Val::Bool(true),
                    secret: false,
                });
            }
            v.extend(codex_detail_mode(current));
            v
        }
        _ => edits(client, gw),
    }
}

/// ChatGPT 桌面版里 Codex 的对话显示方式。
///
/// `STEPS_PROSE` 是 ChatGPT 工作模式用的那一种。选着它时，桌面版每次提交消息都要拿
/// ChatGPT 账号的身份去配工作浏览器，拿不到就不让发（「Work browser access requires an
/// authenticated account」）。身份只来自 Codex 后台答的登录方式，而接管写的
/// `requires_openai_auth = false` 让它恒答「没有」—— API 密钥登录本来也没有身份。于是
/// **不管用户实际登没登录，每条消息都发不出去**（26.1013 的 app.asar 和 openai/codex
/// `get_auth_status_response` 读出来的，本机实测过）。
///
/// 所以接管期间改成桌面版的缺省值 `STEPS_COMMANDS`，还原时照接管记录改回。别的值、
/// 没有这一项的，不碰。
pub const CODEX_DETAIL_MODE: [&str; 2] = ["desktop", "conversationDetailMode"];

fn codex_detail_mode(current: &str) -> Option<Edit> {
    let now = crate::toml::get(current, &CODEX_DETAIL_MODE)
        .ok()
        .flatten()?;
    (now == Val::s("STEPS_PROSE")).then(|| e(&CODEX_DETAIL_MODE, Val::s("STEPS_COMMANDS")))
}

/// 上一次接管写过、这一次不写了的字段，要连同它所在的那一段整个拿掉时，是哪一段。
///
/// 只有 Grok Build 有：网关不再列出某个模型，它那张表留着就是一张选得到、用不了的表
/// （见 [`crate::grok::stale_table`]）。别的客户端照旧记着这样的字段，还原时再收走
pub fn stale_container(client: &str, path: &[String]) -> Option<Vec<String>> {
    match client {
        "grok-build" => crate::grok::stale_table(path),
        _ => None,
    }
}

/// 还原之后**要留在**配置里的字段。只有 Codex 有。
///
/// Codex 给每个会话记下它当时用的 provider（`state_5.sqlite` 的
/// `threads.model_provider`，和 rollout 文件第一行），恢复会话时照记下的
/// 那个来。整段 `[model_providers.thinkwatch]` 删掉，接管期间开的会话就
/// 一个都打不开了：``Model provider `thinkwatch` not found``。所以还原把这
/// 一段改写成一个「影子 OpenAI」—— 和内置的 `openai` 一样用 auth.json 里
/// 的登录、一样走 Responses 和 WebSocket，那些会话还能接着用，只是直连
/// OpenAI。
///
/// - **不写 `base_url`**：Codex 会按登录方式挑 api.openai.com 或 ChatGPT
///   的后端，和内置的一样。但顶层的 `openai_base_url` 只管内置的 `openai`，
///   管不到这里，用户设了它就照抄一份。
/// - 不留密钥，不留 `http_headers`：还原了还替网关署名，是在说谎。
/// - 内置的 `openai` 不能在配置里重新定义，所以影子只能借我们自己的 id。
pub fn leaves_behind(client: &str, now: &Val) -> Vec<Edit> {
    if client != "codex" {
        return Vec::new();
    }
    let f = |k: &str, v: Val| e(&["model_providers", PROVIDER_ID, k], v);
    let mut v = vec![
        f("name", Val::s("OpenAI")),
        f("wire_api", Val::s("responses")),
        f("requires_openai_auth", Val::Bool(true)),
        f("supports_websockets", Val::Bool(true)),
    ];
    if let Val::Obj(top) = now
        && let Some((_, Val::Str(url))) = top.iter().find(|(k, _)| k == "openai_base_url")
        && !url.trim().is_empty()
    {
        v.push(f("base_url", Val::s(url)));
    }
    v
}

/// 还原时**文件里还剩别的东西就不收走**的字段。只有 dsh 的凭据文件有：`version`。
///
/// 它是那个文件的格式标记（见 [`also_edits`]），没有它 dsh 拒绝整个文件。接管时文件
/// 是我们建的，`version` 也就记成「原本没有」；接管期间 dsh 自己往里写了东西（登录
/// 拿到的令牌在 `records` 底下）。还原收走我们加的那几样，文件因为不空而留下 ——
/// 连 `version` 一起收走的话，dsh 连同它自己写的令牌一起拒绝这个文件。
///
/// 补丁（[`Format::Rows`]）和凭据文件（[`Format::Yaml`]）是同一个客户端的两份文件，
/// 按格式分开。
pub fn kept_while_in_use(client: &str, fmt: Format) -> Vec<Vec<String>> {
    match (client, fmt) {
        ("dsh", Format::Yaml) => vec![vec!["version".to_string()]],
        _ => Vec::new(),
    }
}

impl Client {
    /// 按这台机器上装着的版本调整过的样子。
    ///
    /// opencode v2 自己重读配置：改完就生效，不用重启，接管对话框里也就不该再说
    /// 「要重启」。认不出版本时照 v1 说。
    pub fn here(mut self, home: &std::path::Path) -> Client {
        if self.id == "opencode" && crate::opencode::reloads_by_itself(home) {
            self.takes_effect = TakesEffect::Immediately;
            self.costs = &[];
            self.reloads = true;
        }
        self
    }

    /// 这台机器上装了它：痕迹在（[`Client::marker`]），或者找得到它的桌面应用。
    ///
    /// 后一种只有 DeepSeek Harness：桌面版装好、还没打开过的时候，它的家目录还不在，
    /// 可它确实装了（[`crate::paths::dsh_desktop_app`]）。
    pub fn installed(&self, home: &std::path::Path) -> bool {
        self.marker.iter().any(|m| m.resolve(home).exists())
            || (self.id == "dsh" && crate::paths::dsh_desktop_app(home).is_some())
    }

    /// 一个模型写进这个客户端的配置、再读回来的样子：它的配置里没有地方写的规格去掉
    /// （Grok Build 没有收不收图这一项），我们特意不写的也去掉（Qwen Code 的输出上限是每次
    /// 请求都带上的 `max_tokens`，不是能力上限）。拿网关答的去比之前先过一遍它
    pub fn as_written(&self, m: &ModelCard) -> ModelCard {
        match self.id {
            "opencode" => crate::opencode::as_written(m),
            "grok-build" => crate::grok::as_written(m),
            "qwen-code" => crate::qwen::as_written(m),
            _ => crate::pi::as_written(m),
        }
    }

    /// 配置里的模型清单跟网关此刻答的对不上了：多了、少了模型，或者写得进去的规格变了
    /// （上游、路由、手写的规格改过）。顺序不算，同名的只算第一个
    pub fn models_stale(&self, written: &[ModelCard], now: &[ModelCard]) -> bool {
        let norm = |xs: &[ModelCard]| {
            let mut v: Vec<ModelCard> =
                unique(xs).into_iter().map(|m| self.as_written(m)).collect();
            v.sort();
            v
        };
        norm(written) != norm(now)
    }

    /// Check the current connection contract, independently of model lists or
    /// the Lite version that wrote the file. Detection never changes the file.
    pub fn config_needs_update(&self, text: &str) -> bool {
        if self.id == "minimax-code" {
            return crate::minimax::needs_update(text);
        }
        if self.id != "codex" {
            return false;
        }
        let Ok(config) = crate::toml::value(text) else {
            return true;
        };
        let get = |path: &[&str]| config.get(path);
        let provider = |field| ["model_providers", PROVIDER_ID, field];
        let Some(Val::Str(endpoint)) = get(&provider("base_url")) else {
            return true;
        };
        let Some(base) = endpoint.trim_end_matches('/').strip_suffix("/v1") else {
            return true;
        };
        // Credentials are not compared with gateway state: detection must also
        // work offline. Discovery still requires a nonempty token (or NO_KEY).
        if !matches!(get(&provider("experimental_bearer_token")), Some(Val::Str(k)) if !k.trim().is_empty())
        {
            return true;
        }
        let gw = Gateway {
            base: base.into(),
            key: None,
            models: Vec::new(),
        };
        // Reuse the writer's fields, including the active profile's overrides,
        // so a change to the contract also updates the health check.
        edits_for(self, &gw, text)
            .into_iter()
            .filter(|e| !e.secret)
            .any(|e| {
                let path: Vec<_> = e.path.iter().map(String::as_str).collect();
                let want = (e.value != Val::Null).then(|| e.value.normalized());
                get(&path).map(|v| v.normalized()) != want
            })
    }

    /// 配置里此刻写着的模型（只有 [`Client::writes_models`] 的客户端有）。没有那一条
    /// provider 就是 `None`。
    pub fn models_in(&self, text: &str) -> Option<Vec<ModelCard>> {
        match self.id {
            "opencode" => crate::opencode::models_in(text),
            "minimax-code" => crate::minimax::models_in(text),
            "grok-build" => crate::grok::models_in(text),
            "qwen-code" => crate::qwen::models_in(text),
            id => crate::pi::models_in(text, crate::pi::Flavor::of(id)?),
        }
    }

    /// 几个候选文件（[`Client::config`]）里它只读在的第一个，不合并。
    ///
    /// oh-my-pi 是这样：`models.yml` 一在，`models.yaml` 就整个没人读 —— 排在前面的那一份
    /// 盖住的不是同名的几项，是这里写的全部。opencode 是逐层合并的，不一样。
    pub fn reads_first_only(&self) -> bool {
        self.id == "omp"
    }

    /// 手动配置的几步：打开哪个文件、写下面那几项（就是接管时写的那几项，
    /// 见 [`edits`]），密钥要另外填的再加一步。
    ///
    /// **没检测到它的时候也要给。**配置文件不在默认位置、或者装在别的
    /// 用户目录下时，检测不到不等于用不了 —— 照着做一样能接上。
    pub fn manual_steps(&self) -> Vec<Msg> {
        // 它有自己的配置界面，照官方的单机做法在应用里点，不去手改四个文件
        if self.id == crate::desktop::ID {
            return crate::desktop::manual_steps();
        }
        let file = match &self.custom_config {
            Some(p) => crate::paths::shown_path(p),
            None => {
                let i = crate::paths::env_home().map_or(0, |h| self.config_index(&h));
                self.config[i].shown()
            }
        };
        self.manual_steps_for(file)
    }

    /// WSL 里的那一份：文件写成 WSL 终端里的样子（`~/.claude/settings.json`）。
    pub fn manual_steps_wsl(&self, w: &crate::wsl::WslHome) -> Vec<Msg> {
        self.manual_steps_for(w.shown(&self.config_path(&w.home)))
    }

    fn manual_steps_for(&self, file: String) -> Vec<Msg> {
        let mut out = vec![msg!(
            "adopt.manual.file", file = file =>
            "Open {file} and set the fields below."
        )];
        if let Some((code, text)) = self.key_elsewhere {
            out.push(Msg {
                code: code.into(),
                args: BTreeMap::new(),
                text: text.into(),
            });
        }
        if let Some(a) = also(self) {
            out.push(msg!(
                "adopt.manual.also_file", file = a.config.shown() =>
                "The key goes into {file}; the fields below that start with refs or version belong there."
            ));
        }
        out
    }

    /// 要填的网关地址：接管时写进它配置的那一个（有的带 `/v1`，有的不带）
    pub fn endpoint(&self, gw: &Gateway) -> String {
        edits(self, gw)
            .into_iter()
            .find_map(|e| match &e.value {
                Val::Str(s) if !e.secret && (*s == gw.base || *s == gw.v1()) => Some(s.clone()),
                _ => None,
            })
            .unwrap_or_else(|| gw.base.clone())
    }

    /// [`Client::config`] 里写哪一个。
    ///
    /// **接管过的那一个优先**：接管之后用户才建了一份优先级更高的文件时，
    /// 我们的记录和能还原的原文都在原来那一个旁边 —— 换过去就既还原不了，
    /// 也会把「被盖住了」报成「没接管过」。没接管过就挑在的里面优先级最高的，
    /// 这正是客户端自己要写全局配置时挑的那一个（见 `paths::OPENCODE_CONFIGS`）。
    pub fn config_index(&self, home: &std::path::Path) -> usize {
        if self.config.len() > 1 {
            let ours = |l: &Loc| {
                let p = l.resolve(home);
                let real = crate::foreign::resolve(&p).unwrap_or(p);
                std::fs::read_to_string(crate::sentinel::sidecar_path(&real))
                    .ok()
                    .and_then(|t| serde_json::from_str::<crate::sentinel::SidecarRecord>(&t).ok())
                    .is_some_and(|r| r.client == self.id)
            };
            if let Some(i) = self.config.iter().position(ours) {
                return i;
            }
        }
        crate::paths::first_existing(self.config, home)
    }

    /// 没指定配置文件时写的那一个，见 [`Client::config_index`]
    pub fn default_config_path(&self, home: &std::path::Path) -> PathBuf {
        self.config[self.config_index(home)].resolve(home)
    }

    /// 写的那一个：指定了的就是它（[`Client::custom_config`]），没指定就是默认的那一个
    pub fn config_path(&self, home: &std::path::Path) -> PathBuf {
        match &self.custom_config {
            Some(p) => p.clone(),
            None => self.default_config_path(home),
        }
    }

    /// 优先级比写的那一个更高的文件：固定的那几个（`settings.local.json`），
    /// 加上同一份配置里排在它前面的文件名。
    ///
    /// 指定了配置文件的，**挨着默认那一份的也跟着挪**：`CLAUDE_CONFIG_DIR` 挪走的是
    /// 整个目录，`settings.local.json` 在新目录里。候选文件那一层没有了：只认指定的
    /// 那一个
    pub fn shadow_paths(&self, home: &std::path::Path) -> Vec<PathBuf> {
        let Some(custom) = &self.custom_config else {
            let above = &self.config[..self.config_index(home)];
            return self
                .shadowed_by
                .iter()
                .chain(above)
                .map(|l| l.resolve(home))
                .collect();
        };
        let default_dir = self.default_config_path(home).parent().map(PathBuf::from);
        self.shadowed_by
            .iter()
            .map(|l| {
                let p = l.resolve(home);
                match (p.parent(), p.file_name(), custom.parent()) {
                    (Some(dir), Some(name), Some(to)) if default_dir.as_deref() == Some(dir) => {
                        to.join(name)
                    }
                    _ => p,
                }
            })
            .collect()
    }
    /// [`Client::shadow_paths`] 里此刻真的盖住了我们的那些。
    ///
    /// 多数客户端「文件在」就算：那一份整个压在我们上面。dsh 0.1.5 的
    /// `settings.yaml` 按行 id 分节，**只有 `llm-deepseek` 那一节写了 `baseURL`
    /// 才压过补丁**；别的节、或者这一节里只有思考深度之类，和我们并存。
    pub fn live_shadows(&self, home: &std::path::Path) -> Vec<PathBuf> {
        self.shadow_paths(home)
            .into_iter()
            .filter(|p| match self.id {
                "dsh" => std::fs::read_to_string(p).is_ok_and(|t| {
                    crate::yaml::get(&t, &["llm-deepseek", "baseURL"]).is_ok_and(|v| v.is_some())
                }),
                // Grok Build 的 `requirements.toml`：写了 `[models]` 或 `[model.*]` 才压得住我们
                "grok-build" => std::fs::read_to_string(p)
                    .is_ok_and(|t| !crate::grok::overriding(&t).is_empty()),
                // Hermes Agent 的 `.env`：写了 `CUSTOM_BASE_URL` 才算
                "hermes-agent" => std::fs::read_to_string(p)
                    .is_ok_and(|t| !crate::hermes::overriding_env(&t).is_empty()),
                _ => p.exists(),
            })
            .collect()
    }
    /// 注释前缀。JSON 没有 —— 那时哨兵走旁文件。
    pub fn comment_prefix(&self) -> Option<&'static str> {
        comment_prefix(self.format)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 清单多了、少了模型才算对不上，顺序和同名的不算；写不进去的规格变了不算
    #[test]
    fn a_changed_model_list_is_stale_and_a_reordered_one_is_not() {
        let c = adoptable()
            .into_iter()
            .find(|c| c.id == "opencode")
            .unwrap();
        let s = |xs: &[&str]| xs.iter().map(|x| ModelCard::named(*x)).collect::<Vec<_>>();
        assert!(!c.models_stale(&s(&["a", "b"]), &s(&["b", "a", "a"])));
        assert!(c.models_stale(&s(&["a"]), &s(&["a", "b"])));
        assert!(c.models_stale(&s(&["a", "b"]), &s(&[])));
    }

    #[test]
    fn every_client_has_a_distinct_id_and_a_real_path() {
        let cs = adoptable();
        let mut ids: Vec<_> = cs.iter().map(|c| c.id).collect();
        ids.sort_unstable();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n, "有重复的 id");
        for c in &cs {
            let home = std::path::Path::new("/h");
            assert!(
                c.config_path(home).starts_with(home),
                "{} 的路径该在 home 底下",
                c.id
            );
            assert!(!c.name.is_empty());
        }
    }

    #[test]
    fn the_clients_that_need_a_restart_do_not_get_a_silence_warning() {
        // **对需要重开终端的客户端，五分钟收不到请求是完全正常的** ——
        // 用户可能一整天都没重开过终端。那时弹「是不是没生效」是狼来了，
        // 被误报几次之后真正该看的那次也不会看了。
        for c in adoptable() {
            if c.takes_effect == TakesEffect::OnRestart {
                assert!(
                    !c.takes_effect.warns_when_silent(),
                    "{} 需要重开却设了超时提示",
                    c.id
                );
                assert!(
                    c.takes_effect.note().contains("terminal is reopened"),
                    "{} 没在接管那一刻说清要重开",
                    c.id
                );
            }
        }
    }

    #[test]
    fn claude_code_knows_about_the_file_that_shadows_it() {
        // cc-switch 的 #6828 就是栽在这里：我们写了 settings.json，而
        // settings.local.json 里的残留把它遮住了。
        let cc = adoptable()
            .into_iter()
            .find(|c| c.id == "claude-code")
            .unwrap();
        assert!(
            cc.shadowed_by
                .iter()
                .any(|p| p.home_rel().is_some_and(|r| r.contains("settings.local"))),
            "{:?}",
            cc.shadowed_by
        );
    }

    #[test]
    fn adoption_costs_are_stated_where_they_exist() {
        // **接管确认对话框要把它们列出来，不能等用户自己发现** ——
        // 这些不是我们的 bug，但用户会算到我们头上。
        let cc = adoptable()
            .into_iter()
            .find(|c| c.id == "claude-code")
            .unwrap();
        assert!(!cc.costs.is_empty());
        assert!(
            cc.costs.iter().any(|(_, t)| t.contains("Remote Control")),
            "{:?}",
            cc.costs
        );
    }

    #[test]
    fn json_clients_have_no_comment_prefix_so_they_use_the_sidecar() {
        // 严格 JSON 装不下注释 —— 哨兵退化成同目录的旁文件。
        for c in adoptable() {
            match c.format {
                Format::Json => assert!(c.comment_prefix().is_none(), "{}", c.id),
                _ => assert!(c.comment_prefix().is_some(), "{}", c.id),
            }
        }
    }

    #[test]
    fn cursor_is_manual_only_and_says_why() {
        // **不假装能接管。**显示成「已接管」会让用户以为所有流量都在
        // 我们这儿，而 Tab 补全根本不经过。
        let m = manual_only();
        let cursor = m.iter().find(|c| c.name == "Cursor").unwrap();
        assert!(
            cursor.caveat.1.contains("Tab completion"),
            "{}",
            cursor.caveat.1
        );
        // 地址是真实的地址，而不是一个让用户自己去找的说法；**不在句子里**，
        // 界面单独给它一个复制按钮
        let gw = Gateway {
            base: "http://127.0.0.1:8788".into(),
            key: None,
            models: Vec::new(),
        };
        assert_eq!(cursor.endpoint(&gw), "http://127.0.0.1:8788/v1");
        let agy = m.iter().find(|c| c.id == "antigravity-cli").unwrap();
        assert_eq!(
            agy.endpoint(&gw),
            "http://127.0.0.1:8788",
            "Antigravity CLI 不要 /v1"
        );
        for c in &m {
            for step in c.steps() {
                assert!(!step.text.contains("127.0.0.1"), "{}：{}", c.name, step);
                assert!(!step.text.contains('{'), "{}：{}", c.name, step);
            }
        }
        assert!(
            !adoptable().iter().any(|c| c.name == "Cursor"),
            "Cursor 不该在接管表里"
        );
    }

    /// **每一句给人看的话都要带码。**
    ///
    /// 漏一个不会报错、不会崩，只会让中文界面上那一行悄悄变成英文 ——
    /// 而这正是 v0.10.0 干过的事：错误全上了码，接管的代价和提醒没有，
    /// 于是客户端页整页是英文。
    #[test]
    fn every_sentence_here_carries_a_code() {
        for c in adoptable() {
            for (code, text) in c.costs {
                assert!(!code.is_empty(), "{}：「{text}」没有码", c.id);
                assert!(!text.is_empty(), "{}：{code} 没有英文原句", c.id);
            }
        }
        let gw = Gateway {
            base: "http://127.0.0.1:8787".into(),
            key: None,
            models: Vec::new(),
        };
        let _ = &gw;
        for m in manual_only() {
            assert!(!m.steps().is_empty(), "{}：没有步骤", m.name);
            for step in m.steps() {
                assert!(!step.code.is_empty(), "{}：步骤没有码", m.name);
            }
            assert!(!m.caveat().code.is_empty(), "{}：提醒没有码", m.name);
        }
        for c in adoptable() {
            for step in c.manual_steps() {
                assert!(!step.code.is_empty(), "{}：手动配置的步骤没有码", c.id);
            }
        }
    }

    /// 没检测到的客户端也要能照着手动配上：打开哪个文件、写哪几项、填哪个地址。
    #[test]
    fn every_adoptable_client_says_how_to_do_it_by_hand() {
        let gw = Gateway {
            base: "http://127.0.0.1:18790".into(),
            key: Some("tw-k".into()),
            models: Vec::new(),
        };
        let by = |id: &str| adoptable().into_iter().find(|c| c.id == id).unwrap();
        // 各要各的写法：Claude Code 和 Claude Desktop 不带 /v1，其余带（Pi 和 oh-my-pi 的
        // provider 带 /v1，Claude 那几个模型自己另写不带的）
        assert_eq!(by("claude-code").endpoint(&gw), "http://127.0.0.1:18790");
        assert_eq!(by("claude-desktop").endpoint(&gw), "http://127.0.0.1:18790");
        for id in ["codex", "opencode", "zed", "aider", "dsh", "pi", "omp"] {
            assert_eq!(by(id).endpoint(&gw), "http://127.0.0.1:18790/v1", "{id}");
        }
        for c in adoptable() {
            assert!(!edits(&c, &gw).is_empty(), "{}：没有要写的字段", c.id);
            // Claude Desktop 在它自己的界面里配，不打开文件
            if c.id == crate::desktop::ID {
                assert_eq!(c.manual_steps().len(), 3);
                continue;
            }
            let steps = c.manual_steps();
            // 写法按平台（`~/…` 或 `%USERPROFILE%\…`），各自的样子见 paths 里那条测试
            assert_eq!(steps[0].arg("file"), c.config[0].shown(), "{}", c.id);
        }
        // Zed 的密钥不在配置文件里，多一步在它自己的设置里填
        assert_eq!(by("zed").manual_steps().len(), 2);
        assert_eq!(by("claude-code").manual_steps().len(), 1);
        // dsh 的密钥在另一份文件里，多一步说在哪
        assert_eq!(by("dsh").manual_steps().len(), 2);
    }

    /// **`note()` 给的是整句，不是半截。**这两个 `note()` 都会被接到
    /// 别的句子前后去，半截话接上去就是一句读不通的话 —— 而它不会报错，
    /// 只会让用户读到 `…on this machine Do not take it…`。
    #[test]
    fn a_note_is_a_whole_sentence() {
        let notes = [
            Verified::Measured.note(),
            Verified::FieldsOnly.note(),
            TakesEffect::Immediately.note(),
            TakesEffect::OnRestart.note(),
        ];
        for n in notes {
            let first = n.chars().next().expect("note 不为空");
            assert!(
                first.is_uppercase(),
                "「{n}」小写开头，接在别的句子后面读不通"
            );
            assert!(n.ends_with('.'), "「{n}」没有句号，后面再接一句就连成一片");
        }
    }

    /// 指定了配置文件的：写的是它，默认位置照旧说得出来；`settings.local.json` 这种
    /// 挨着默认那一份的，跟着挪到它旁边
    #[test]
    fn a_custom_config_is_the_one_written_and_its_neighbours_move_with_it() {
        let home = PathBuf::from("/nowhere/home");
        let under = |rel: &str| crate::paths::under(&home, rel);
        let mut c = adoptable()
            .into_iter()
            .find(|c| c.id == "claude-code")
            .unwrap();
        c.custom_config = Some(under("work/claude/settings.json"));
        assert_eq!(c.config_path(&home), under("work/claude/settings.json"));
        assert_eq!(c.default_config_path(&home), under(".claude/settings.json"));
        assert_eq!(
            c.shadow_paths(&home),
            vec![under("work/claude/settings.local.json")]
        );
        assert_eq!(
            c.manual_steps()[0].arg("file"),
            crate::paths::shown_path(&under("work/claude/settings.json"))
        );

        // 几个候选里挑一个的（opencode）：指定了就只认那一个，没有「排在前面的」
        let mut o = adoptable()
            .into_iter()
            .find(|c| c.id == "opencode")
            .unwrap();
        o.custom_config = Some(under("cfg/opencode.json"));
        assert_eq!(o.config_path(&home), under("cfg/opencode.json"));
        assert!(o.shadow_paths(&home).is_empty());
    }

    /// 一次改几个文件、位置由自己决定的两个，配置位置不能换；表里不带指定的文件
    #[test]
    fn only_single_file_clients_can_move_their_config() {
        for c in adoptable() {
            let fixed = c.id == crate::desktop::ID || c.id == "dsh";
            assert_eq!(crate::locations::layout(c.id).is_some(), !fixed, "{}", c.id);
            assert!(
                c.custom_config.is_none(),
                "{}：表里不带指定的配置文件",
                c.id
            );
        }
    }

    /// Codex 2026-04 起不读 `OPENAI_BASE_URL` 了（openai/codex 4b8bab6）：shell 里 export 着
    /// 它不该再被说成盖住了接管写的值
    #[test]
    fn codex_no_longer_watches_openai_base_url() {
        let codex = adoptable().into_iter().find(|c| c.id == "codex").unwrap();
        assert!(!codex.env_vars.contains(&"OPENAI_BASE_URL"));
        assert!(codex.env_vars.contains(&"CODEX_HOME"));
    }

    /// Pi 和 oh-my-pi 只写自己那一个 provider：改内置的，`/login` 的凭据就跟着发到网关去了
    #[test]
    fn pi_and_omp_write_a_provider_of_their_own() {
        let gw = Gateway::keyed("http://127.0.0.1:8788", "tw-k", vec!["claude-x".into()]);
        for id in ["pi", "omp"] {
            let c = adoptable().into_iter().find(|c| c.id == id).unwrap();
            for e in edits(&c, &gw) {
                assert_eq!(
                    e.path[..2],
                    ["providers".to_string(), PROVIDER_ID.to_string()],
                    "{id}：{:?}",
                    e.path
                );
            }
            assert!(c.writes_models && c.reloads, "{id}");
            assert_eq!(c.verified, Verified::FieldsOnly, "{id}");
        }
    }

    /// DeepSeek Harness 桌面版装好还没打开过：家目录还不在，那一行照样算装了
    #[test]
    fn the_dsh_desktop_app_counts_as_dsh_installed() {
        let d = tempfile::tempdir().unwrap();
        let dsh = adoptable().into_iter().find(|c| c.id == "dsh").unwrap();
        assert!(!dsh.installed(d.path()));
        let app = if cfg!(target_os = "macos") {
            "Applications/DeepSeek Harness.app"
        } else if cfg!(windows) {
            "AppData/Local/Programs/DeepSeek Harness/DeepSeek Harness.exe"
        } else {
            // Linux 版没有发布，没有可认的位置
            return;
        };
        let p = crate::paths::under(d.path(), app);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "").unwrap();
        assert!(dsh.installed(d.path()));
        assert_eq!(crate::paths::dsh_desktop_app(d.path()), Some(p));
    }

    /// 码重了等于两句不同的话共用一条译文 —— 改其中一句，另一句会跟着
    /// 变，而没有任何东西会说出来。
    #[test]
    fn no_two_sentences_share_a_code() {
        let mut seen = std::collections::BTreeMap::new();
        for c in adoptable() {
            for (code, text) in c.costs {
                if let Some(other) = seen.insert(*code, *text) {
                    assert_eq!(other, *text, "{code} 被两句话共用了");
                }
            }
        }
    }
}
