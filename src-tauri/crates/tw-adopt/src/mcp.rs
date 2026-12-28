//! 把一个 MCP server 从一个客户端搬到另一个。
//!
//! **写入复用接管那一套**：字段级合并、写前全文备份、展示 diff 让用户
//! 确认、认符号链接、写完读回来对一遍。风险和接管完全一样，
//! 所以规矩也一样。
//!
//! 「从所有客户端移除」那一项是**应急开关的替代品**：发现某个 server
//! 有问题时，一次操作从所有客户端拿掉，不用去五个文件里各删一遍。它比
//! 「留一个 `enabled: false` 的中间状态」更直接 —— 它真的删了。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tw_types::{Msg, msg};

use crate::clients::Format;
use crate::foreign::{self, Applied, Change, ForeignError};
use crate::json::Val;
use crate::paths::Loc;

/// 搬 MCP server 时的失败。
///
/// **英文只写一遍**：`Display` 就是 [`McpError::msg`] 的原句，界面拿码去翻。
#[derive(Debug, thiserror::Error)]
pub enum McpError {
    #[error("{}", self.msg())]
    UnknownClient(String),
    #[error("{}", self.msg())]
    Parse { client: String, msg: String },
    #[error(transparent)]
    Write(#[from] ForeignError),
    #[error("{}", self.msg())]
    NotThere { client: String, name: String },
    /// 不能写的那个理由，带码。见 [`Target::why_not`]
    #[error("{}", self.msg())]
    NotCopyable { client: String, why: Msg },
}

impl McpError {
    /// 给人看的那句话，带码。
    pub fn msg(&self) -> Msg {
        match self {
            McpError::UnknownClient(client) => msg!(
                "adopt.mcp.unknown_client", client = client =>
                "{client} is not a client we know"
            ),
            McpError::Parse { client, msg } => msg!(
                "adopt.mcp.parse_failed", client = client, detail = msg =>
                "the MCP configuration of {client} could not be parsed, so nothing was changed: \
                 {detail}"
            ),
            McpError::Write(e) => e.msg(),
            McpError::NotThere { client, name } => msg!(
                "adopt.mcp.not_there", client = client, name = name =>
                "{client} has no MCP server named `{name}`"
            ),
            // **理由那半句本来就有自己的码**（`adopt.mcp.unverified_format` 那几条），
            // 套进一句「格式未验证」里就又成了英文 —— 直接说理由
            McpError::NotCopyable { why, .. } => why.clone(),
        }
    }
}

/// 一个能被写入的 MCP 配置位置。
#[derive(Debug, Clone)]
pub struct Target {
    pub client: &'static str,
    pub name: &'static str,
    /// 按优先级从高到低；读写的是在的里面最高的那一个，见
    /// [`crate::paths::first_existing`]
    pub config: &'static [Loc],
    pub format: Format,
    /// server 挂在哪条路径下面（`["mcpServers"]`）。
    ///
    /// opencode 的 server 有两处能放（扁平的 `mcp.<名>` 和 v2 的
    /// `mcp.servers.<名>`），读和删按 [`crate::opencode::mcp_servers`] 找，
    /// 这里只写两处共同的那一段
    pub key: &'static [&'static str],
    /// 能不能往里写。
    ///
    /// **不能写的照样列在清单里**（看得见是第一目标），只是
    /// 不给复制按钮。
    pub copyable: bool,
    /// 不能写的话，为什么。能写的这里是 `None`
    pub why_not: Option<(&'static str, &'static str)>,
    /// 用户为这台电脑上的它指定的 MCP 文件（见 [`crate::locations`]）。**给了就只认它**。
    /// 表里都是 `None`，由桌面端按用户的设置填上
    pub custom_path: Option<PathBuf>,
}

impl Target {
    /// 不能写的理由，带码。
    pub fn why_not(&self) -> Option<Msg> {
        self.why_not.map(|(code, text)| Msg {
            code: code.to_string(),
            args: BTreeMap::new(),
            text: text.to_string(),
        })
    }
}

/// 能往里写的那几个，以及为什么另外几个不行。
///
/// 判据是**我们有没有实际见过那个形状**。`mcpServers` 那三家和 Codex 的
/// `mcp_servers` 在本机都有真实样本，字段名一致（`command` / `args` /
/// `env`）；opencode、Zed、Antigravity CLI、Pi、oh-my-pi、Grok Build、Qwen Code 和
/// Hermes Agent 的 MCP 段本机没有样本，**照着猜写进去，用户拿到的是一份客户端读不懂的
/// 配置** —— 那比不提供这个功能糟得多。
pub fn targets() -> Vec<Target> {
    vec![
        Target {
            client: "claude-code",
            name: "Claude Code",
            config: &[Loc::Home(".claude.json")],
            format: Format::Json,
            key: &["mcpServers"],
            copyable: true,
            why_not: None,
            custom_path: None,
        },
        Target {
            client: "claude-desktop",
            name: "Claude Desktop",
            config: &[crate::paths::CLAUDE_DESKTOP_CONFIG],
            format: Format::Json,
            key: &["mcpServers"],
            copyable: true,
            why_not: None,
            custom_path: None,
        },
        Target {
            client: "cursor",
            name: "Cursor",
            config: &[Loc::Home(".cursor/mcp.json")],
            format: Format::Json,
            key: &["mcpServers"],
            copyable: true,
            why_not: None,
            custom_path: None,
        },
        Target {
            client: "codex",
            name: "Codex",
            config: &[Loc::Home(".codex/config.toml")],
            format: Format::Toml,
            key: &["mcp_servers"],
            copyable: true,
            why_not: None,
            custom_path: None,
        },
        Target {
            client: "opencode",
            name: "opencode",
            config: crate::paths::OPENCODE_CONFIGS,
            format: Format::Json,
            key: &["mcp"],
            copyable: false,
            why_not: Some((
                code!("adopt.mcp.unverified_format"),
                "this client's MCP configuration format is not verified yet, and writing to it could leave the client unable to read its own configuration",
            )),
            custom_path: None,
        },
        // JSONC（agy 允许注释和尾逗号），顶层 `mcpServers`，但远程 server
        // 用的是 `serverUrl`，本机没有样本。照着文档猜写进去，客户端读不懂
        // 就是用户的损失 —— 先只读
        Target {
            client: "antigravity-cli",
            name: "Antigravity CLI",
            config: &[crate::paths::AGY_MCP_CONFIG],
            format: Format::Json,
            key: &["mcpServers"],
            copyable: false,
            why_not: Some((
                code!("adopt.mcp.unverified_format"),
                "this client's MCP configuration format is not verified yet, and writing to it could leave the client unable to read its own configuration",
            )),
            custom_path: None,
        },
        Target {
            client: "zed",
            name: "Zed",
            config: &[crate::paths::ZED_SETTINGS],
            format: Format::Json,
            key: &["context_servers"],
            copyable: false,
            why_not: Some((
                code!("adopt.mcp.zed_structure"),
                "Zed's context servers use a different structure and do not take the command/args form",
            )),
            custom_path: None,
        },
        // mcode reads strict JSON. Project and plugin files are scan-only.
        Target {
            client: "minimax-code",
            name: "MiniMax Code",
            config: &[crate::paths::MINIMAX_MCP],
            format: Format::Json,
            key: &["mcpServers"],
            copyable: true,
            why_not: None,
            custom_path: None,
        },
        // Pi 0.99 起的 MCP 和 oh-my-pi 自己的那一份：顶层 `mcpServers`，写法和 Claude 的一样
        // （Pi 的文档说 Claude 那几家的条目原样抄过来就行）。只从文档和源码里查证过、本机没有
        // 样本 —— 先只读
        Target {
            client: "pi",
            name: "Pi",
            config: &[crate::paths::PI_MCP],
            format: Format::Json,
            key: &["mcpServers"],
            copyable: false,
            why_not: Some((
                code!("adopt.mcp.unverified_format"),
                "this client's MCP configuration format is not verified yet, and writing to it could leave the client unable to read its own configuration",
            )),
            custom_path: None,
        },
        Target {
            client: "omp",
            name: "oh-my-pi",
            config: &[crate::paths::OMP_MCP],
            format: Format::Json,
            key: &["mcpServers"],
            copyable: false,
            why_not: Some((
                code!("adopt.mcp.unverified_format"),
                "this client's MCP configuration format is not verified yet, and writing to it could leave the client unable to read its own configuration",
            )),
            custom_path: None,
        },
        // 下面三家的 MCP 段只从源码里查过字段，本机没有样本：先只读，理由和 opencode 一样。
        // Grok Build 的在 config.toml 的 `[mcp_servers.<名>]`
        Target {
            client: "grok-build",
            name: "Grok Build",
            config: &[crate::paths::GROK_CONFIG],
            format: Format::Toml,
            key: &["mcp_servers"],
            copyable: false,
            why_not: Some((
                code!("adopt.mcp.unverified_format"),
                "this client's MCP configuration format is not verified yet, and writing to it could leave the client unable to read its own configuration",
            )),
            custom_path: None,
        },
        // Qwen Code 的在 settings.json 的 `mcpServers`
        Target {
            client: "qwen-code",
            name: "Qwen Code",
            config: &[crate::paths::QWEN_SETTINGS],
            format: Format::Json,
            key: &["mcpServers"],
            copyable: false,
            why_not: Some((
                code!("adopt.mcp.unverified_format"),
                "this client's MCP configuration format is not verified yet, and writing to it could leave the client unable to read its own configuration",
            )),
            custom_path: None,
        },
        // Hermes Agent 的在 config.yaml 的 `mcp_servers`
        Target {
            client: "hermes-agent",
            name: "Hermes Agent",
            config: &[crate::paths::HERMES_CONFIG],
            format: Format::Yaml,
            key: &["mcp_servers"],
            copyable: false,
            why_not: Some((
                code!("adopt.mcp.unverified_format"),
                "this client's MCP configuration format is not verified yet, and writing to it could leave the client unable to read its own configuration",
            )),
            custom_path: None,
        },
        // **只读**：dsh 的 MCP server 是补丁里的一行 `@deepseek-ai/dsh-mcp-client`，
        // 扫描把它们列出来（见 tw-scan）。往里写要按 id 插一行插件，那是另一种结构
        Target {
            client: "dsh",
            name: "DeepSeek Harness",
            config: &[crate::paths::DSH_PATCH],
            format: Format::Rows,
            key: &["mcpServers"],
            copyable: false,
            why_not: Some((
                code!("adopt.mcp.dsh_rows"),
                "DeepSeek Harness keeps each MCP server as a plugin row in its patch file, which is listed here but not written to",
            )),
            custom_path: None,
        },
    ]
}

pub fn target(client: &str) -> Result<Target, McpError> {
    targets()
        .into_iter()
        .find(|t| t.client == client)
        .ok_or_else(|| McpError::UnknownClient(client.to_string()))
}

impl Target {
    /// 没指定时读写的那一个：几个候选里在的那个
    pub fn default_path(&self, home: &Path) -> PathBuf {
        self.config[crate::paths::first_existing(self.config, home)].resolve(home)
    }
    /// 读写的那一个：指定了的就是它，没指定就是默认的那一个
    pub fn path(&self, home: &Path) -> PathBuf {
        match &self.custom_path {
            Some(p) => p.clone(),
            None => self.default_path(home),
        }
    }
    /// 给人看的路径。
    pub fn shown(&self) -> String {
        if let Some(p) = &self.custom_path {
            return crate::paths::shown_path(p);
        }
        let i =
            crate::paths::env_home().map_or(0, |h| crate::paths::first_existing(self.config, &h));
        self.config[i].shown()
    }
    /// 这台电脑上有没有这个客户端：MCP 页只给有的客户端画一列。
    ///
    /// 三条里占一条就算有：用户给它指定过 MCP 文件（他说有就有）、MCP 文件在、
    /// 客户端自己的目录在。目录用接管那张表的标记，不在那张表里的（Cursor、
    /// Antigravity CLI）用配置位置的默认目录。**没有 MCP 文件不等于没装** ——
    /// 装了 Cursor 还没配过 MCP 的人，也要能把服务器复制过去
    pub fn present(&self, home: &Path) -> bool {
        if self.custom_path.is_some() || self.path(home).exists() {
            return true;
        }
        match crate::clients::adoptable()
            .into_iter()
            .find(|c| c.id == self.client)
        {
            Some(c) => c.installed(home),
            None => {
                crate::locations::layout(self.client).is_some_and(|l| l.dir.resolve(home).exists())
            }
        }
    }
    fn check(&self) -> Result<(), McpError> {
        if self.copyable {
            Ok(())
        } else {
            Err(McpError::NotCopyable {
                client: self.client.to_string(),
                // 这一条是护栏：界面对不能写的目标根本不给按钮
                why: self.why_not().unwrap_or_else(|| {
                    msg!(
                        "adopt.mcp.not_copyable", client = self.client =>
                        "the MCP configuration format of {client} is unverified, so it is not \
                         written to"
                    )
                }),
            })
        }
    }
}

fn parse_err(client: &str, e: impl std::fmt::Display) -> McpError {
    McpError::Parse {
        client: client.into(),
        msg: e.to_string(),
    }
}

fn semantic(t: &Target, text: &str) -> Result<Val, McpError> {
    match t.format {
        Format::Json => crate::json::value(text).map_err(|e| parse_err(t.client, e)),
        Format::Toml => crate::toml::value(text).map_err(|e| parse_err(t.client, e)),
        Format::Yaml | Format::Rows => Err(parse_err(t.client, "MCP configuration is not YAML")),
    }
}

fn put(t: &Target, text: &str, path: &[&str], v: &Val) -> Result<String, McpError> {
    match t.format {
        Format::Json => crate::json::set(text, path, v).map_err(|e| parse_err(t.client, e)),
        Format::Toml => crate::toml::set(text, path, v).map_err(|e| match e {
            // 对象里的 null 已经当「没设」略过了（见 `crate::toml`），剩下的是没有
            // 不改意思的写法的那种。**说的是这个 server，不是说目标文件坏了**
            crate::toml::TErr::Null(field) => McpError::NotCopyable {
                client: t.client.to_string(),
                why: msg!(
                    "adopt.mcp.toml_null", field = field, client = t.name =>
                    "{field} is null, and {client} keeps its MCP servers in TOML, which has no \
                     null, so nothing was changed"
                ),
            },
            e => parse_err(t.client, e),
        }),
        Format::Yaml | Format::Rows => Err(parse_err(t.client, "MCP configuration is not YAML")),
    }
}

fn drop_(t: &Target, text: &str, path: &[&str]) -> Result<String, McpError> {
    match t.format {
        Format::Json => crate::json::remove(text, path).map_err(|e| parse_err(t.client, e)),
        Format::Toml => crate::toml::remove(text, path).map_err(|e| parse_err(t.client, e)),
        Format::Yaml | Format::Rows => Err(parse_err(t.client, "MCP configuration is not YAML")),
    }
}

fn refs(path: &[String]) -> Vec<&str> {
    path.iter().map(String::as_str).collect()
}

fn empty(f: Format) -> &'static str {
    match f {
        Format::Json => "{}\n",
        _ => "",
    }
}

/// 放 MCP server 的那几个键，各家的写法（见 [`targets`]）
const SERVER_ROOTS: &[&str] = &["mcpServers", "mcp_servers", "mcp", "context_servers"];

/// server 里装着令牌的那几个键：环境变量和请求头
const SECRET_KEYS: &[&str] = &[
    "env",
    "environment",
    "headers",
    "http_headers",
    "env_http_headers",
    "oauth",
    "clientSecret",
    "client_secret",
];

/// 一份配置里 MCP server 的环境变量和请求头的值。
///
/// **画 diff 之前拿它们打码**：它们多半是令牌（`GITHUB_PERSONAL_ACCESS_TOKEN`、
/// `Authorization: Bearer …`），而界面上画的是整份文件 —— `~/.claude.json` 里每一个
/// server、每个项目下的 server 都在里面。认不出的格式、解析不了的文件就当没有
pub fn server_secrets(format: Format, text: &str) -> Vec<String> {
    fn strings(v: &Val, out: &mut Vec<String>) {
        match v {
            Val::Str(s) => out.push(s.clone()),
            Val::Arr(es) => es.iter().for_each(|x| strings(x, out)),
            Val::Obj(ms) => ms.iter().for_each(|(_, x)| strings(x, out)),
            _ => {}
        }
    }
    fn walk(v: &Val, in_servers: bool, out: &mut Vec<String>) {
        match v {
            Val::Obj(ms) => {
                for (k, x) in ms {
                    if in_servers && SECRET_KEYS.contains(&k.as_str()) {
                        strings(x, out);
                    } else {
                        walk(x, in_servers || SERVER_ROOTS.contains(&k.as_str()), out);
                    }
                }
            }
            Val::Arr(es) => es.iter().for_each(|x| walk(x, in_servers, out)),
            _ => {}
        }
    }
    let v = match format {
        Format::Json => crate::json::value(text).ok(),
        Format::Toml => crate::toml::value(text).ok(),
        // Hermes Agent 的 config.yaml：接管画的是整份文件，`mcp_servers` 里的令牌一样要盖住
        Format::Yaml => crate::yamlval::value(text).ok(),
        Format::Rows => None,
    };
    let mut out = Vec::new();
    if let Some(v) = v {
        walk(&v, false, &mut out);
    }
    out
}

/// 一次改动，算好了还没落盘。
#[derive(Debug, Clone)]
pub struct Plan {
    pub client: String,
    pub path: PathBuf,
    pub before: Option<String>,
    pub after: String,
    pub noop: bool,
    /// 这次改的是哪个键，按层级（`mcpServers`、server 名）
    pub field: Vec<String>,
    /// 删掉这个键。否则是写入
    pub remove: bool,
}

/// 读一个 server 的配置原样。
pub fn read_server(t: &Target, home: &Path, name: &str) -> Result<Val, McpError> {
    let text = foreign::read(&t.path(home))?.unwrap_or_default();
    if text.trim().is_empty() {
        return Err(McpError::NotThere {
            client: t.client.into(),
            name: name.into(),
        });
    }
    let v = semantic(t, &text)?;
    let Val::Obj(_) = &v else {
        return Err(parse_err(t.client, "the root is not an object"));
    };
    let not_there = || McpError::NotThere {
        client: t.client.into(),
        name: name.into(),
    };
    // opencode 的两种写法都读，交出去的是别的客户端认的那种样子
    if t.client == "opencode" {
        return crate::opencode::mcp_servers(&v)
            .into_iter()
            .find(|m| m.name == name)
            .map(|m| m.portable())
            .ok_or_else(not_there);
    }
    let servers = lookup(&v, t.key);
    match servers {
        Some(Val::Obj(ms)) => ms
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
            .ok_or_else(not_there),
        _ => Err(not_there()),
    }
}

fn lookup<'a>(v: &'a Val, path: &[&str]) -> Option<&'a Val> {
    let mut cur = v;
    for k in path {
        let Val::Obj(ms) = cur else { return None };
        cur = &ms.iter().find(|(mk, _)| mk == k)?.1;
    }
    Some(cur)
}

/// 一个 server 的路径：挂载路径后面接上它的名字。
fn server_path(t: &Target, name: &str) -> Vec<String> {
    t.key
        .iter()
        .map(|k| k.to_string())
        .chain(std::iter::once(name.to_string()))
        .collect()
}

// mcode ignores unknown transports and treats missing `enabled` as true. Do not
// silently activate a disabled server, discard credentials or guess its transport.
fn validate_minimax_server(name: &str, value: &Val) -> Result<(), McpError> {
    let get = |k| value.get(&[k]);
    let exists = |k| {
        get(k)
            .and_then(Val::as_str)
            .is_some_and(|s| !s.trim().is_empty())
    };
    let mode = get("type").and_then(Val::as_str).unwrap_or("");
    let stdio = exists("command") && get("url").is_none() && matches!(mode, "" | "stdio");
    let remote = exists("url")
        && get("command").is_none()
        && matches!(mode, "" | "http" | "streamable-http" | "sse")
        && get("url")
            .and_then(Val::as_str)
            .is_some_and(|s| s.starts_with("https://") || s.starts_with("http://"));
    let string_map = |key| match get(key) {
        None => true,
        Some(Val::Obj(ms)) => ms.iter().all(|(_, v)| matches!(v, Val::Str(_))),
        _ => false,
    };
    if name.trim().is_empty()
        || name.chars().any(char::is_control)
        || !(stdio || remote)
        || !matches!(get("type"), None | Some(Val::Str(_)))
        || !matches!(get("enabled"), None | Some(Val::Bool(_)))
        || !string_map("env")
        || !string_map("headers")
        || get("args")
            .is_some_and(|v| !matches!(v, Val::Arr(a) if a.iter().all(|x| matches!(x,Val::Str(_)))))
        || (remote && (get("env").is_some() || get("args").is_some()))
        || (stdio && (get("headers").is_some() || get("oauth").is_some()))
        || [
            "disabled",
            "http_headers",
            "env_http_headers",
            "bearer_token_env_var",
            "environment",
            "builtin",
        ]
        .iter()
        .any(|k| get(k).is_some())
    {
        return Err(parse_err(
            "minimax-code",
            "expected an mcode stdio command or HTTP/SSE URL with compatible options",
        ));
    }
    Ok(())
}

/// 把一份 server 配置写进某个客户端。**只动那一个键。**
pub fn plan_copy(t: &Target, home: &Path, name: &str, value: &Val) -> Result<Plan, McpError> {
    t.check()?;
    let path = t.path(home);
    let before = foreign::read(&path)?;
    let base = before
        .clone()
        .unwrap_or_else(|| empty(t.format).to_string());
    let field = server_path(t, name);
    if t.client == "minimax-code" {
        validate_minimax_server(name, value)?;
    }
    let after = put(t, &base, &refs(&field), value)?;
    if t.client == "minimax-code" && serde_json::from_str::<serde_json::Value>(&after).is_err() {
        return Err(parse_err(t.client, "mcode requires strict JSON"));
    }
    Ok(Plan {
        noop: before.as_deref() == Some(after.as_str()),
        field,
        remove: false,
        client: t.client.into(),
        path,
        before,
        after,
    })
}

/// 从某个客户端拿掉一个 server。
pub fn plan_remove(t: &Target, home: &Path, name: &str) -> Result<Plan, McpError> {
    let path = t.path(home);
    let before = foreign::read(&path)?;
    let Some(base) = before.clone() else {
        return Err(McpError::NotThere {
            client: t.client.into(),
            name: name.into(),
        });
    };
    // opencode 的同名 server 可能扁平的和 `servers` 里各有一份：两处都删，
    // 只删一处的话另一处会顶上来
    let paths = if t.client == "opencode" {
        let v = semantic(t, &base)?;
        crate::opencode::mcp_paths(&v, name)
    } else {
        vec![server_path(t, name)]
    };
    let mut after = base.clone();
    for p in &paths {
        after = drop_(t, &after, &refs(p))?;
    }
    Ok(Plan {
        noop: after == base,
        field: paths
            .into_iter()
            .next()
            .unwrap_or_else(|| server_path(t, name)),
        remove: true,
        client: t.client.into(),
        path,
        before,
        after,
    })
}

/// 落盘。**和接管走同一套护栏。**
pub fn apply(t: &Target, plan: &Plan, backup_root: &Path) -> Result<Applied, McpError> {
    let base = plan
        .before
        .clone()
        .unwrap_or_else(|| empty(t.format).to_string());
    let expect = semantic(t, &base)?;
    let want = semantic(t, &plan.after)?;
    // 除了那一个键，其余必须逐字段一致
    let key = t.key[0];
    let strip = |v: &Val| -> Val {
        match v {
            Val::Obj(ms) => Val::Obj(
                ms.iter()
                    .filter(|(k, _)| k != key)
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            ),
            other => other.clone(),
        }
    };
    let untouched = strip(&expect).normalized();

    Ok(foreign::apply(
        &Change {
            path: &plan.path,
            before: plan.before.as_deref(),
            after: &plan.after,
            // MCP 的 env 里可能有密钥，而我们正把它抄进另一个文件
            carries_secret: true,
        },
        backup_root,
        |text| {
            let got = match t.format {
                Format::Json => crate::json::value(text).map_err(|e| e.to_string())?,
                Format::Toml => crate::toml::value(text).map_err(|e| e.to_string())?,
                Format::Yaml | Format::Rows => return Err("MCP configuration is not YAML".into()),
            };
            if strip(&got).normalized() != untouched {
                return Err(format!("something other than {key} changed"));
            }
            if got.normalized() != want.normalized() {
                return Err("the edited content is not what was expected".into());
            }
            Ok(())
        },
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home_with(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        for (rel, text) in files {
            let p = home.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
        }
        (d, home)
    }

    const CLAUDE: &str = r#"{
  "numStartups": 42,
  "tipsHistory": { "x": 1 },
  "mcpServers": {
    "filesystem": { "command": "npx", "args": ["-y", "server-filesystem", "/path/to/workspace"] }
  }
}
"#;

    #[test]
    fn only_clients_found_on_this_computer_are_present() {
        let (_d, home) = home_with(&[]);
        for c in ["claude-code", "cursor", "codex", "antigravity-cli"] {
            assert!(!target(c).unwrap().present(&home), "{c} 什么都没有");
        }

        // 装了 Cursor、还没配过 MCP：目录在就算有，好把服务器复制过去
        std::fs::create_dir_all(home.join(".cursor")).unwrap();
        // Claude Code 只有 ~/.claude.json、没有 ~/.claude：MCP 文件在也算
        std::fs::write(home.join(".claude.json"), "{}\n").unwrap();
        // Codex 走接管那张表的标记
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        for c in ["claude-code", "cursor", "codex"] {
            assert!(target(c).unwrap().present(&home), "{c}");
        }
        assert!(!target("antigravity-cli").unwrap().present(&home));
    }

    #[test]
    fn a_client_whose_mcp_file_the_user_named_is_present() {
        let (_d, home) = home_with(&[]);
        let mut t = target("antigravity-cli").unwrap();
        t.custom_path = Some(home.join("elsewhere/mcp_config.json"));
        assert!(t.present(&home));
    }

    #[test]
    fn copying_a_server_leaves_the_rest_of_the_file_alone() {
        // ~/.claude.json 有六万多字节，里面装着一堆和我们无关的状态。
        let (d, home) = home_with(&[(".claude.json", CLAUDE), (".cursor/mcp.json", "{}\n")]);
        let src = target("claude-code").unwrap();
        let dst = target("cursor").unwrap();
        let v = read_server(&src, &home, "filesystem").unwrap();

        let p = plan_copy(&dst, &home, "filesystem", &v).unwrap();
        apply(&dst, &p, &d.path().join("backups")).unwrap();

        let out = std::fs::read_to_string(home.join(".cursor/mcp.json")).unwrap();
        assert!(out.contains("server-filesystem"), "{out}");
        // 源文件一个字节都不该动
        assert_eq!(
            std::fs::read_to_string(home.join(".claude.json")).unwrap(),
            CLAUDE
        );
    }

    #[test]
    fn copying_into_a_file_full_of_other_settings_keeps_them() {
        let (d, home) = home_with(&[
            (".claude.json", CLAUDE),
            (
                ".cursor/mcp.json",
                "{\n  \"我的设置\": \"别动\",\n  \"mcpServers\": {\n    \"别的\": { \"command\": \"x\" }\n  }\n}\n",
            ),
        ]);
        let v = read_server(&target("claude-code").unwrap(), &home, "filesystem").unwrap();
        let dst = target("cursor").unwrap();
        let p = plan_copy(&dst, &home, "filesystem", &v).unwrap();
        apply(&dst, &p, &d.path().join("backups")).unwrap();
        let out = std::fs::read_to_string(home.join(".cursor/mcp.json")).unwrap();
        assert!(out.contains("\"我的设置\": \"别动\""), "{out}");
        assert!(out.contains("\"别的\""), "{out}");
        assert!(out.contains("server-filesystem"), "{out}");
    }

    #[test]
    fn copying_into_codex_writes_toml_not_json() {
        let (d, home) = home_with(&[
            (".claude.json", CLAUDE),
            (
                ".codex/config.toml",
                "model = \"gpt-5\"\n\n[projects.\"/a\"]\ntrust_level = \"trusted\"\n",
            ),
        ]);
        let v = read_server(&target("claude-code").unwrap(), &home, "filesystem").unwrap();
        let dst = target("codex").unwrap();
        let p = plan_copy(&dst, &home, "filesystem", &v).unwrap();
        apply(&dst, &p, &d.path().join("backups")).unwrap();
        let out = std::fs::read_to_string(home.join(".codex/config.toml")).unwrap();
        assert!(out.contains("[mcp_servers.filesystem]"), "{out}");
        // 用户的项目授权一条都不能少
        assert!(out.contains("[projects.\"/a\"]"), "{out}");
        assert!(out.contains("model = \"gpt-5\""), "{out}");
    }

    /// JSON 里写成 `null` 的键就是「没设」。TOML 没有 null：**不写这个键**，而不是写成
    /// 空串 —— `cwd = ""` 是另一个意思，`env = ""` 让 Codex 连整份配置都读不进去
    #[test]
    fn a_null_in_a_json_server_is_left_out_of_toml_rather_than_written_as_empty() {
        let (d, home) = home_with(&[
            (
                ".claude.json",
                r#"{ "mcpServers": {
                  "fs": { "command": "npx", "args": ["-y", "fs"], "cwd": null, "env": { "A": "1", "B": null } },
                  "odd": { "command": "x", "args": ["-y", null] }
                } }"#,
            ),
            (".codex/config.toml", "model = \"gpt-5\"\n"),
        ]);
        let src = target("claude-code").unwrap();
        let dst = target("codex").unwrap();
        let v = read_server(&src, &home, "fs").unwrap();
        let p = plan_copy(&dst, &home, "fs", &v).unwrap();
        apply(&dst, &p, &d.path().join("backups")).unwrap();
        let out = std::fs::read_to_string(home.join(".codex/config.toml")).unwrap();
        let get = |k: &[&str]| {
            let mut path = vec!["mcp_servers", "fs"];
            path.extend_from_slice(k);
            crate::toml::get(&out, &path).unwrap()
        };
        assert_eq!(get(&["cwd"]), None, "{out}");
        assert_eq!(get(&["env", "B"]), None, "{out}");
        assert_eq!(get(&["env", "A"]), Some(Val::s("1")), "{out}");
        assert_eq!(get(&["command"]), Some(Val::s("npx")), "{out}");
        assert!(!out.contains("\"\""), "{out}");

        // 参数里的 null 去掉了就是换了参数的位置：不写，说出来
        let v = read_server(&src, &home, "odd").unwrap();
        let e = plan_copy(&dst, &home, "odd", &v).unwrap_err();
        assert_eq!(e.msg().code, "adopt.mcp.toml_null", "{e}");
        assert!(e.to_string().contains("args"), "{e}");
    }

    #[test]
    fn removing_takes_only_that_one_server() {
        let two = r#"{
  "numStartups": 42,
  "mcpServers": {
    "filesystem": { "command": "npx" },
    "postgres": { "command": "mcp-postgres" }
  }
}
"#;
        let (d, home) = home_with(&[(".claude.json", two)]);
        let t = target("claude-code").unwrap();
        let p = plan_remove(&t, &home, "filesystem").unwrap();
        apply(&t, &p, &d.path().join("backups")).unwrap();
        let out = std::fs::read_to_string(home.join(".claude.json")).unwrap();
        assert!(!out.contains("filesystem"), "{out}");
        assert!(out.contains("postgres"), "{out}");
        assert!(out.contains("numStartups"), "{out}");
    }

    #[test]
    fn a_client_whose_shape_we_have_not_verified_is_refused_out_loud() {
        // **照着猜写进去，用户拿到的是一份客户端读不懂的配置** ——
        // 那比不提供这个功能糟得多。
        let (_d, home) = home_with(&[(".claude.json", CLAUDE)]);
        let v = read_server(&target("claude-code").unwrap(), &home, "filesystem").unwrap();
        for c in [
            "zed",
            "opencode",
            "antigravity-cli",
            "pi",
            "omp",
            "grok-build",
            "qwen-code",
            "hermes-agent",
        ] {
            let t = target(c).unwrap();
            let e = plan_copy(&t, &home, "filesystem", &v).unwrap_err();
            assert!(matches!(e, McpError::NotCopyable { .. }), "{e}");
            // 而且要说清为什么
            assert!(e.to_string().len() > 20, "{e}");
        }
    }

    /// Hermes Agent 的 config.yaml 里，server 的环境变量和请求头一样当成令牌（画 diff
    /// 之前盖住），别处的值不算
    #[test]
    fn yaml_server_tokens_are_found_for_the_diff() {
        let text = "model:\n  default: m\nmcp_servers:\n  github:\n    command: npx\n    env:\n      GITHUB_PERSONAL_ACCESS_TOKEN: ghp_0123456789\n  notion:\n    url: https://mcp.notion.com/mcp\n    headers:\n      Authorization: \"Bearer ntn-secret\"\n";
        let got = server_secrets(Format::Yaml, text);
        assert!(got.contains(&"ghp_0123456789".to_string()), "{got:?}");
        assert!(got.contains(&"Bearer ntn-secret".to_string()), "{got:?}");
        assert!(!got.iter().any(|s| s == "npx" || s == "m"), "{got:?}");
    }

    /// opencode 的两种写法都读得出来，交出去的是别的客户端认的样子；同名的
    /// 以 `servers` 里的为准
    #[test]
    fn opencode_servers_are_read_in_either_shape() {
        let oc = r#"{
  // v1 的扁平写法和 v2 的 servers 混在一起
  "mcp": {
    "timeout": { "catalog": 5000 },
    "fs": { "type": "local", "command": ["old-fs"] },
    "git": { "type": "local", "command": ["mcp-git", "--repo", "."], "environment": { "T": "x" } },
    "servers": { "fs": { "type": "local", "command": ["npx", "-y", "server-fs"], "disabled": false } },
  },
}
"#;
        let (_d, home) = home_with(&[(".config/opencode/opencode.jsonc", oc)]);
        let t = target("opencode").unwrap();
        assert_eq!(
            read_server(&t, &home, "fs").unwrap(),
            crate::json::value(r#"{"command": "npx", "args": ["-y", "server-fs"]}"#).unwrap()
        );
        assert_eq!(
            read_server(&t, &home, "git").unwrap(),
            crate::json::value(
                r#"{"command": "mcp-git", "args": ["--repo", "."], "env": {"T": "x"}}"#
            )
            .unwrap()
        );
        assert!(matches!(
            read_server(&t, &home, "timeout"),
            Err(McpError::NotThere { .. })
        ));
    }

    /// 从 opencode 移除一个两处都有的 server：两处都删，不然另一处会顶上来
    #[test]
    fn removing_from_opencode_takes_both_shapes() {
        let oc = r#"{
  "mcp": {
    "fs": { "type": "local", "command": ["old-fs"] },
    "servers": { "fs": { "type": "local", "command": ["new-fs"] }, "git": { "type": "local", "command": ["g"] } }
  }
}
"#;
        let (d, home) = home_with(&[(".config/opencode/opencode.jsonc", oc)]);
        let t = target("opencode").unwrap();
        let p = plan_remove(&t, &home, "fs").unwrap();
        assert_eq!(p.field, ["mcp", "servers", "fs"]);
        apply(&t, &p, &d.path().join("backups")).unwrap();
        let out = std::fs::read_to_string(home.join(".config/opencode/opencode.jsonc")).unwrap();
        assert!(!out.contains("fs"), "{out}");
        assert!(out.contains("\"git\""), "{out}");
    }

    #[test]
    fn a_verification_failure_leaves_the_target_untouched() {
        // 和接管走同一套护栏：写回校验过不了就一个字节都不写。
        let (d, home) = home_with(&[(".cursor/mcp.json", "{ 坏的 }")]);
        let t = target("cursor").unwrap();
        let e = plan_copy(&t, &home, "x", &Val::Obj(vec![])).unwrap_err();
        assert!(matches!(e, McpError::Parse { .. }), "{e}");
        assert_eq!(
            std::fs::read_to_string(home.join(".cursor/mcp.json")).unwrap(),
            "{ 坏的 }"
        );
        let _ = d;
    }

    #[test]
    fn removing_something_that_is_not_there_is_a_noop_not_an_error() {
        let (_d, home) = home_with(&[(".claude.json", CLAUDE)]);
        let t = target("claude-code").unwrap();
        let p = plan_remove(&t, &home, "没这个").unwrap();
        assert!(p.noop);
    }

    #[test]
    fn reading_from_a_client_that_does_not_have_it_says_so() {
        let (_d, home) = home_with(&[(".claude.json", CLAUDE)]);
        let t = target("claude-code").unwrap();
        let e = read_server(&t, &home, "postgres").unwrap_err();
        assert!(matches!(e, McpError::NotThere { .. }), "{e}");
    }

    #[test]
    fn the_backup_is_made_before_a_copy_just_like_an_adoption() {
        let (d, home) = home_with(&[(".claude.json", CLAUDE), (".cursor/mcp.json", "{}\n")]);
        let v = read_server(&target("claude-code").unwrap(), &home, "filesystem").unwrap();
        let dst = target("cursor").unwrap();
        let p = plan_copy(&dst, &home, "filesystem", &v).unwrap();
        let a = apply(&dst, &p, &d.path().join("backups")).unwrap();
        assert_eq!(std::fs::read_to_string(&a.backup).unwrap(), "{}\n");
    }
}
