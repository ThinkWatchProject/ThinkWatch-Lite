//! 「我明明配了，为什么没生效」。
//!
//! 这是接管类工具最常见的支持问题。原因有六种，而**它们的排查难度差得
//! 很远** —— 所以这里不做「一个笼统的健康检查」，而是把六条各自查一遍、
//! 各自给出能直接执行的下一步。
//!
//! 一条纪律贯穿全文件：**报告是我们的职责，修改是他的权利**。
//! 我们会说出「你的 ~/.zshrc 第 42 行导出了 ANTHROPIC_BASE_URL」，并给出
//! 那条 `sed` 命令，但绝不替他执行 —— 那是他的 shell 配置，不是我们的。
//!
//! 还有一条更要紧的：**静态扫描证明不了「接管真的生效了」**。优先级链
//! 有五层，任何一层出意外都会让静态结论出错。真正可靠的验证只有一个：
//! 等一个真实请求过来（观察窗口，见 [`crate::watch`]）。

use std::path::{Path, PathBuf};

use tw_types::{Msg, msg};

use crate::clients::{Client, Format, TakesEffect, Verified, adoptable};
use crate::foreign;
use crate::sentinel::{self, SidecarRecord};
use crate::wsl::WslHome;

/// 一个客户端此刻的样子。
#[derive(Debug, Clone)]
pub struct Detected {
    pub id: &'static str,
    pub name: &'static str,
    pub path: PathBuf,
    /// 跟完符号链接的真实路径
    pub real: PathBuf,
    /// 这台机器上装了它
    pub installed: bool,
    /// 配置文件存在
    pub has_config: bool,
    /// 接管过，时间戳来自旁文件
    pub adopted_at_ms: Option<u64>,
    /// 接管时留的那份全文备份，旁文件里记的路径。它在哪个数据目录里，就是哪一份
    /// ThinkWatch Lite 接管的（[`foreign::is_ours`]）。没接管着就没有
    pub backup: Option<PathBuf>,
    /// 配置里此刻的端点。**读出来的，不是我们记的** —— 「我们写过」
    /// 和「现在还是那样」是两回事
    pub endpoint: Option<String>,
    pub shadows: Vec<PathBuf>,
    pub takes_effect: TakesEffect,
    pub verified: Verified,
    pub format: Format,
    pub costs: Vec<Msg>,
    /// 配置里此刻写着的模型（只有 [`Client::writes_models`] 的客户端有）
    pub models: Option<Vec<crate::clients::ModelCard>>,
    /// 模型基础规格以外的客户端配置过期了（缺少网关推理档位的声明）
    pub model_config_stale: bool,
    /// Managed connection fields do not satisfy the current client contract.
    pub config_needs_update: bool,
    /// 这台电脑上它由组织统一管理，接管不了：托管配置在哪。只有 Claude Desktop 会有
    pub managed: Option<String>,
}

fn endpoint_of(c: &Client, text: &str) -> Option<String> {
    let path: Vec<&str> = match c.id {
        "claude-code" => vec!["env", "ANTHROPIC_BASE_URL"],
        "codex" => vec!["model_providers", crate::clients::PROVIDER_ID, "base_url"],
        // 两种写法都认，v2 原生的那一条优先
        "opencode" => return crate::opencode::endpoint(text),
        // 默认模型选着的是我们的那一张才算
        "grok-build" => return crate::grok::endpoint(text),
        // 选着的模型是我们那一组里的一条才算
        "qwen-code" => return crate::qwen::endpoint(text),
        // provider 还是 `custom` 才算
        "hermes-agent" => return crate::hermes::endpoint(text),
        "zed" => vec![
            "language_models",
            "openai_compatible",
            "ThinkWatch",
            "api_url",
        ],
        "aider" => vec!["openai-api-base"],
        "dsh" => vec!["llm-deepseek", "config", "baseURL"],
        // provider 本身的地址。Claude 那几个模型自己另写的不带 /v1 的地址不算在这里
        "pi" | "omp" => vec!["providers", crate::clients::PROVIDER_ID, "baseUrl"],
        "minimax-code" => vec![
            "custom_provider",
            crate::clients::PROVIDER_ID,
            "options",
            "baseURL",
        ],
        "claude-desktop" => vec!["inferenceGatewayBaseUrl"],
        _ => return None,
    };
    // **Codex 的那一段不等于它在用的那一段。**还原之后
    // `[model_providers.thinkwatch]` 还在（影子 OpenAI，见
    // `clients::leaves_behind`），只是顶层的 `model_provider` 不再选它
    if c.id == "codex"
        && crate::toml::get(text, &["model_provider"]).ok().flatten()
            != Some(crate::json::Val::s(crate::clients::PROVIDER_ID))
    {
        return None;
    }
    match c.format {
        Format::Json => crate::json::get(text, &path)
            .ok()
            .flatten()
            .map(|v| v.to_line()),
        Format::Toml => crate::toml::get(text, &path)
            .ok()
            .flatten()
            .map(|v| v.to_line()),
        Format::Yaml => crate::yaml::get(text, &path).ok().flatten(),
        Format::Rows => crate::rows::get(text, &path)
            .ok()
            .flatten()
            .map(|v| v.to_line()),
    }
}

pub fn detect_one(c: &Client, home: &Path) -> Detected {
    let c = &c.clone().here(home);
    let path = c.config_path(home);
    let real = foreign::resolve(&path).unwrap_or_else(|_| path.clone());
    let text = std::fs::read_to_string(&real).ok();
    let rec: Option<SidecarRecord> = std::fs::read_to_string(sentinel::sidecar_path(&real))
        .ok()
        .and_then(|t| serde_json::from_str::<SidecarRecord>(&t).ok())
        .filter(|r| r.client == c.id);
    Detected {
        id: c.id,
        name: c.name,
        installed: c.installed(home) || text.is_some(),
        has_config: text.is_some(),
        adopted_at_ms: rec.as_ref().map(|r| r.adopted_at_ms),
        backup: rec.map(|r| PathBuf::from(r.backup)),
        endpoint: text.as_deref().and_then(|t| endpoint_of(c, t)),
        models: text
            .as_deref()
            .filter(|_| c.writes_models)
            .and_then(|t| c.models_in(t)),
        model_config_stale: text.as_deref().is_some_and(|t| {
            if c.id == "opencode" {
                crate::opencode::thinking_stale(t)
            } else {
                crate::pi::Flavor::of(c.id).is_some_and(|f| crate::pi::thinking_stale(t, f))
            }
        }),
        config_needs_update: c.config_needs_update(text.as_deref().unwrap_or("")),
        shadows: c.live_shadows(home),
        takes_effect: c.takes_effect,
        verified: c.verified,
        format: c.format,
        costs: c
            .costs
            .iter()
            .map(|(code, text)| Msg {
                code: (*code).into(),
                args: Default::default(),
                text: (*text).into(),
            })
            .collect(),
        managed: (c.id == crate::desktop::ID)
            .then(|| crate::desktop::managed(home))
            .flatten(),
        path,
        real,
    }
}

/// 扫一遍本机。**只读，不写任何东西。**
pub fn detect(home: &Path) -> Vec<Detected> {
    adoptable().iter().map(|c| detect_one(c, home)).collect()
}

// ---------------------------------------------------------------- 诊断

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// 这就是原因
    Blocking,
    /// 可疑，但不一定是它
    Suspect,
    /// 查过了，没问题。**要说出来** —— 没风险的时候要说「安全」，
    /// 而不是让这一项消失
    Clear,
}

/// 一条发现。
///
/// **三句话都带码。**这一屏是「为什么没生效」的答案，桌面版要用中文
/// 说出来；英文原句是给命令行和不认识这个码的客户端的退路。
#[derive(Debug, Clone)]
pub struct Finding {
    pub level: Level,
    pub title: Msg,
    pub detail: Msg,
    /// 用户可以自己执行的下一步。**我们不替他执行。**
    pub fix: Option<Msg>,
}

/// `ps` 的 `etime`：`[[dd-]hh:]mm:ss`。
///
/// macOS 的 `ps` 没有 `etimes`（整秒），只有这个格式；`lstart` 是本地化
/// 日期，解析它反而更脆。
#[cfg(not(windows))]
fn parse_etime(s: &str) -> Option<u64> {
    let (days, rest) = match s.split_once('-') {
        Some((d, r)) => (d.trim().parse::<u64>().ok()?, r),
        None => (0, s),
    };
    let mut parts: Vec<u64> = rest
        .split(':')
        .map(|p| p.trim().parse().ok())
        .collect::<Option<_>>()?;
    while parts.len() < 3 {
        parts.insert(0, 0);
    }
    Some(days * 86400 + parts[0] * 3600 + parts[1] * 60 + parts[2])
}

/// `ps -Ao pid=,etime=,comm=` 的一行：跑了多少秒、进程名。
///
/// 两个平台给的 `comm` 不是一回事：macOS 上是可执行文件的**完整路径**
/// （可以带空格，`Claude Helper (Renderer).app/…`），Linux 上是内核记的
/// 进程名，最多 15 个字节、不带路径。取最后一个 `/` 之后那段，两边就都是
/// 名字了。
#[cfg(not(windows))]
fn parse_ps_line(line: &str) -> Option<(u64, &str)> {
    let line = line.trim_start();
    let (_pid, rest) = line.split_once(char::is_whitespace)?;
    let rest = rest.trim_start();
    let (etime, comm) = rest.split_once(char::is_whitespace)?;
    let comm = comm.trim();
    let name = comm.rsplit('/').next().unwrap_or(comm);
    Some((parse_etime(etime)?, name))
}

/// 进程名是不是这些标记之一开头的。
///
/// **比开头，不比包含**：包含的话 `zed` 会认下任何名字里带这三个字母的
/// 进程。也不比全名：Linux 把进程名截到 15 个字节，带目标三元组的二进制
/// 名截完只剩前一段，而那一段仍然以标记开头。
#[cfg(not(windows))]
fn is_one_of(name: &str, markers: &[&str]) -> bool {
    markers.iter().any(|m| name.starts_with(m))
}

/// 正在跑的进程里，匹配这些标记的那些各自启动于什么时候（毫秒时间戳）。
///
/// **npm 装的客户端认的是真正干活的那个原生进程**：Codex 的 npm 包是个
/// node 包装层（进程名 `node`），它再起 `vendor/…/codex`；Claude Code 和
/// opencode 的 npm 包直接装原生二进制。认 `node` 等于认下这台机器上所有
/// node 程序，所以不认。
#[cfg(not(windows))]
fn running_since(markers: &[&str]) -> Vec<u64> {
    // 写死绝对路径：按 PATH 找的话，谁往 PATH 前面塞一个同名程序，它就跟着
    // 应用一起跑起来了。macOS 和常见 Linux 发行版上都在这里（/bin 在
    // Fedora、Arch、新的 Debian/Ubuntu 上是指向 /usr/bin 的链接）。
    //
    // 极简发行版可能根本没装 procps：那时起不来，当成「没在跑」 —— 这一条
    // 本来就是个提示，不值得为它报错。
    let Ok(out) = std::process::Command::new("/bin/ps")
        .args(["-Ao", "pid=,etime=,comm="])
        .output()
    else {
        return Vec::new();
    };
    let now = crate::now_ms();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(parse_ps_line)
        .filter(|(_, name)| is_one_of(name, markers))
        .map(|(secs, _)| now.saturating_sub(secs * 1000))
        .collect()
}

/// Windows 上没有 `ps`。
///
/// 起 PowerShell 问 `Get-Process` 也能拿到，但那要半秒钟才出结果，而这一条
/// 是诊断页面上的一行字 —— 直接枚举，快装接口都在 kernel32 里。
///
/// **打不开的进程直接跳过**：别的用户跑的、以及系统进程，`OpenProcess` 会
/// 失败。那不是错误，只是我们看不见它 —— 而我们要找的客户端是这个用户自己
/// 起的，本来就在能看见的那一堆里。
#[cfg(windows)]
fn running_since(markers: &[&str]) -> Vec<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    /// FILETIME 从 1601-01-01 起算，单位 100 纳秒。这个常数是它到 unix
    /// 纪元之间的毫秒数。
    const EPOCH_DELTA_MS: u64 = 11_644_473_600_000;

    /// 进程的创建时刻，毫秒时间戳。
    fn started_ms(pid: u32) -> Option<u64> {
        // SAFETY: 只问信息，不动进程。失败返回空句柄，下面判掉了。
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if h.is_null() {
            return None;
        }
        let mut created = FILETIME::default();
        let (mut exit, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        // SAFETY: 句柄有效，四个出参都是本地变量。后三个用不上，但这个
        // 函数不接受空指针。
        let ok = unsafe {
            windows_sys::Win32::System::Threading::GetProcessTimes(
                h,
                &mut created,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        };
        // SAFETY: 上面刚开的，只关这一次。
        unsafe { CloseHandle(h) };
        if ok == 0 {
            return None;
        }
        let ticks = ((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64;
        // 1601 年之前没有进程；真拿到个小得离谱的值也不该算出一个负的
        // 时间戳来，所以用 checked_sub
        (ticks / 10_000).checked_sub(EPOCH_DELTA_MS)
    }

    // SAFETY: 参数是常量，失败返回 INVALID_HANDLE_VALUE，下面判掉了。
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return Vec::new();
    }
    let mut e = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut out = Vec::new();
    // SAFETY: 句柄有效，`e.dwSize` 已经按文档填好 —— 不填这个函数会直接失败。
    let mut more = unsafe { Process32FirstW(snap, &mut e) } != 0;
    while more {
        let name = String::from_utf16_lossy(
            &e.szExeFile[..e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0)],
        );
        if markers.iter().any(|m| exe_matches(&name, m))
            && let Some(ms) = started_ms(e.th32ProcessID)
        {
            out.push(ms);
        }
        // SAFETY: 同上。返回 0 表示枚举完了。
        more = unsafe { Process32NextW(snap, &mut e) } != 0;
    }
    // SAFETY: 快照句柄，只关这一次。
    unsafe { CloseHandle(snap) };
    out
}

/// Windows 的进程表里这个可执行文件（`claude.exe`、`codex-x86_64-pc-windows-msvc.exe`）
/// 是不是这个标记的。
///
/// **认名字本身，不认「里面有这几个字母」**：`TombRaider.exe` 里有 `aider`，但它不是
/// Aider。名字去掉扩展名（`.exe`、`.EXE` 都算）之后，要么就是标记，要么以标记开头、
/// 紧跟一个分隔符 —— 带目标三元组的 npm 二进制是后一种。
///
/// **名字本身的大小写照原样比。**Windows 的文件名不分大小写，可 Claude Desktop 是
/// `Claude.exe`、Claude Code 是 `claude.exe`，这两个客户端靠的正是这一点区分（见表里的
/// `process`）；不分的话，诊断会拿另一个应用的进程去判断「重启过没有」。
#[cfg(any(windows, test))]
fn exe_matches(exe: &str, marker: &str) -> bool {
    let stem = match exe.len().checked_sub(4) {
        Some(i) if exe.is_char_boundary(i) && exe[i..].eq_ignore_ascii_case(".exe") => &exe[..i],
        _ => exe,
    };
    stem.strip_prefix(marker)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['-', '_', '.', ' ']))
}

/// 「查过了，没有同名变量」那一条的标题和正文。
///
/// **每个平台一套消息码，不共用一句再往里填词。**界面按码翻译整句：两个
/// 平台说的本来就是两句话（一个是 shell 文件，一个是注册表），共用一个码的
/// 话，界面那边的译文只能照着其中一个平台写 —— 另一个平台就会读到一句不对
/// 的中文。查过哪些地方要**说出来**，否则「没有」这句话没人知道它有多可信。
#[cfg(not(windows))]
fn nothing_else_sets_it() -> (Msg, Msg) {
    shell_files_clear()
}

/// 查的是 shell 配置时的那一条：unix 上，和 WSL 里。
fn shell_files_clear() -> (Msg, Msg) {
    (
        msg!("adopt.diag.no_exports" => "No shell file exports a variable of the same name"),
        msg!("adopt.diag.no_exports.detail" => "Checked .zshrc, .zprofile, .bashrc and the rest."),
    )
}
#[cfg(windows)]
fn nothing_else_sets_it() -> (Msg, Msg) {
    (
        msg!("adopt.diag.no_registry_env" => "No environment variable of the same name is set"),
        msg!("adopt.diag.no_registry_env.detail" => "Checked the user and the machine environment variables."),
    )
}

/// 一处「同名变量在别处被设过」。
///
/// **句子由各平台那一支整句给出**，理由见 `nothing_else_sets_it`：unix 上是
/// 「某文件第几行导出了它」，Windows 上是「注册表里某个键下设了它」—— 后者
/// 没有文件，也没有行号。
pub struct EnvConflict {
    /// 在哪儿、设了哪个变量。
    pub title: Msg,
    /// 怎么把它去掉。**一句照着做就行的话**，不是一条通用建议。
    pub fix: Msg,
    /// 「这个客户端读环境变量，于是它盖住了写进配置的值」。unix 上说的是
    /// 「这一行」，Windows 上是「这个变量」—— 也是两句话。
    pub overrides: fn(client: &str) -> Msg,
}

/// 别处设过同名变量的地方。
///
/// 这件事要紧的原因见 `diagnose` 里那一段：**环境变量会盖住我们写进配置文件的
/// 值**，而那正是「接管了但没生效」最常见的一种。
#[cfg(not(windows))]
fn env_conflicts(home: &Path, names: &[&str]) -> Vec<EnvConflict> {
    shell_exports(home, names)
        .into_iter()
        .map(|(f, line, name)| EnvConflict {
            title: shell_export(&f.display().to_string(), &name, line),
            // 命令给出来，执行与否是他的事
            fix: delete_line(&f, line),
            overrides: shell_overrides,
        })
        .collect()
}

/// WSL 里 shell 配置导出的同名变量。路径写 WSL 里的样子（`/home/u/.bashrc`），
/// 删行的命令是 GNU sed 的 —— 用户是在 WSL 的终端里执行它。
fn wsl_env_conflicts(w: &WslHome, names: &[&str]) -> Vec<EnvConflict> {
    shell_exports(&w.home, names)
        .into_iter()
        .map(|(f, line, name)| {
            let path = w.linux_path(&f);
            EnvConflict {
                title: shell_export(&path, &name, line),
                fix: delete_line_gnu(&path, line),
                overrides: shell_overrides,
            }
        })
        .collect()
}

fn shell_export(path: &str, name: &str, line: usize) -> Msg {
    msg!(
        "adopt.diag.shell_export",
        path = path,
        name = name,
        line = line
        => "{path} exports {name} on line {line}"
    )
}

fn shell_overrides(client: &str) -> Msg {
    msg!(
        "adopt.diag.shell_export.overrides",
        client = client
        => "{client} reads the environment, so this line overrides what was written here."
    )
}

/// Windows 上没有 shell 配置这回事。
///
/// 同名变量设在注册表里：`HKCU\Environment` 是这个用户的，
/// `HKLM\…\Session Manager\Environment` 是整台机器的。**两处都要看** ——
/// 只看用户那一处的话，一个由管理员设在机器级的变量会照样盖住我们写的值，
/// 而诊断会说「没有同名变量」。
///
/// 只报名字，不报值：这些变量里可能装着别的服务的密钥，而这一条要回答的
/// 只是「有没有」。
#[cfg(windows)]
fn env_conflicts(_home: &Path, names: &[&str]) -> Vec<EnvConflict> {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_ANY, RegGetValueW,
    };

    use crate::wide;
    fn is_set(root: HKEY, sub: &str, name: &str) -> bool {
        let (sub, name) = (wide(sub), wide(name));
        let mut len: u32 = 0;
        // SAFETY: 两个字符串都以 NUL 结尾；缓冲区传空指针只为问「在不在」，
        // 函数那时只回写需要的字节数。
        let rc = unsafe {
            RegGetValueW(
                root,
                sub.as_ptr(),
                name.as_ptr(),
                RRF_RT_ANY,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut len,
            )
        };
        rc == 0
    }

    fn registry_overrides(client: &str) -> Msg {
        msg!(
            "adopt.diag.registry_env.overrides",
            client = client
            => "{client} reads the environment, so this variable overrides what was written here."
        )
    }

    const USER: &str = "Environment";
    const MACHINE: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
    let mut out = Vec::new();
    for n in names {
        if is_set(HKEY_CURRENT_USER, USER, n) {
            out.push(EnvConflict {
                title: msg!(
                    "adopt.diag.registry_env", name = n, key = format!(r"HKCU\{USER}")
                    => "{name} is set in the registry under {key}"
                ),
                overrides: registry_overrides,
                // **删掉，不是设成空**：一个设成空串的变量仍然是「设过的」，
                // 照样会盖住配置文件里的值。改完要重开终端才生效。
                fix: msg!(
                    "adopt.diag.unset_env", name = n, root = "HKCU", key = USER
                    => "reg delete \"{root}\\{key}\" /v {name} /f  (open a new terminal afterwards)"
                ),
            });
        }
        if is_set(HKEY_LOCAL_MACHINE, MACHINE, n) {
            out.push(EnvConflict {
                title: msg!(
                    "adopt.diag.registry_env", name = n, key = format!(r"HKLM\{MACHINE}")
                    => "{name} is set in the registry under {key}"
                ),
                overrides: registry_overrides,
                // 机器级的那份要管理员才改得动，说出来免得他照着跑一次被拒
                fix: msg!(
                    "adopt.diag.unset_env_machine", name = n, root = "HKLM", key = MACHINE
                    => "reg delete \"{root}\\{key}\" /v {name} /f  (needs an administrator terminal)"
                ),
            });
        }
    }
    out
}

/// 删掉某个文件第几行的那条命令。
///
/// **两个平台的 sed 不是一个 sed。**macOS 的 BSD sed 里 `-i` 必须跟一个备份
/// 后缀（空串就是不备份）；GNU sed 的后缀是贴在 `-i` 上的，`-i ''` 会把 `''`
/// 当成脚本、把 `'3d'` 当成文件名 —— 照抄过去只会报「找不到文件 3d」。两句
/// 不同的命令，各用各的码。
#[cfg(target_os = "macos")]
fn delete_line(path: &Path, line: usize) -> Msg {
    msg!(
        "adopt.diag.delete_line",
        path = path.display(),
        line = line
        => "sed -i '' '{line}d' {path}"
    )
}
#[cfg(all(not(windows), not(target_os = "macos")))]
fn delete_line(path: &Path, line: usize) -> Msg {
    delete_line_gnu(&path.display().to_string(), line)
}

/// GNU sed 的那一句。Linux 上用它；**WSL 里也是它**，路径是 WSL 里的写法。
fn delete_line_gnu(path: &str, line: usize) -> Msg {
    msg!(
        "adopt.diag.delete_line_gnu",
        path = path,
        line = line
        => "sed -i '{line}d' {path}"
    )
}

/// 要看的 shell 配置文件，相对 home，以及它是不是 fish 的。
///
/// bash 登录时读 `.bash_profile`、`.bash_login`、`.profile` 里先找到的那一个，
/// 交互时读 `.bashrc`；Linux 上多数人用的是 bash，这几个都得在。
///
/// **Windows 上也要**：那里没有 shell 配置，但 WSL 里有（[`diagnose_wsl`]）。
const SHELL_FILES: &[(&str, bool)] = &[
    (".zshrc", false),
    (".zprofile", false),
    (".zshenv", false),
    (".bashrc", false),
    (".bash_profile", false),
    (".bash_login", false),
    (".profile", false),
    (".config/fish/config.fish", true),
];

/// 这一行导出了哪些变量。
///
/// **只认真的导出语句，而且按变量名整个比**，不看「这一行里有没有这串字」：
/// `export ANTHROPIC_BASE_URL_OLD=…` 不是在设 `ANTHROPIC_BASE_URL`，而
/// `echo $OPENAI_BASE_URL` 什么也没设。
///
/// - sh 系：`export A=1 B=2`、`export A`（把已有的变量导出去，一样算）。
/// - fish：`set` 带上导出标志才算 —— `-x`、`-gx`、`-Ux`、`--export`，标志
///   可以分开写。`set -e` 是删掉它，不算。**`set -x` 在 bash 里是另一回事**
///   （打开命令回显），所以这一套只用在 fish 的文件上。
///
/// 注释掉的不算。**这个判断很便宜，但漏掉它就会天天误报** —— 而误报几次
/// 之后，真正该看的那一次也不会被看。
fn exported_names(line: &str, fish: bool) -> Vec<&str> {
    let t = line.trim_start();
    if t.starts_with('#') {
        return Vec::new();
    }
    let mut words = t.split_whitespace();
    let is_name = |w: &str| {
        !w.is_empty()
            && !w.starts_with(|c: char| c.is_ascii_digit())
            && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    if fish {
        if words.next() != Some("set") {
            return Vec::new();
        }
        let (mut export, mut erase) = (false, false);
        for w in words {
            if let Some(long) = w.strip_prefix("--") {
                export |= long == "export";
                erase |= long == "erase";
            } else if let Some(short) = w.strip_prefix('-') {
                export |= short.contains('x');
                erase |= short.contains('e');
            } else {
                // 标志之后第一个词就是变量名
                return if export && !erase && is_name(w) {
                    vec![w]
                } else {
                    Vec::new()
                };
            }
        }
        Vec::new()
    } else {
        if words.next() != Some("export") {
            return Vec::new();
        }
        words
            .take_while(|w| !w.starts_with('#'))
            .map(|w| w.split_once('=').map_or(w, |(n, _)| n))
            .filter(|n| is_name(n))
            .collect()
    }
}

/// 这一行给 `name` 导出的值，认得出的话：引号里的一段，或者到空白为止的一段。
///
/// **认不出就是 `None`**：只写了 `export NAME`（值在前面别处赋的）、值里有要展开的
/// `$`、反引号（单引号里的不展开，照字面算）。
fn exported_value(line: &str, fish: bool, name: &str) -> Option<String> {
    let t = line.trim_start();
    let rest = if fish {
        // `set -gx NAME 值`：名字后面那一段
        let mut words = t.split_whitespace().skip(1);
        let at = words.find(|w| !w.starts_with('-'))?;
        if at != name {
            return None;
        }
        let start = t.find(&format!(" {name}"))? + name.len() + 1;
        t[start..].trim_start()
    } else {
        // `export A=1 NAME=值`：整个词以 `NAME=` 开头的那一处
        let key = format!("{name}=");
        let start = t
            .match_indices(&key)
            .find(|(i, _)| t[..*i].ends_with(char::is_whitespace))?
            .0;
        &t[start + key.len()..]
    };
    let (v, literal) = if let Some(r) = rest.strip_prefix('\'') {
        (&r[..r.find('\'')?], true)
    } else if let Some(r) = rest.strip_prefix('"') {
        (&r[..r.find('"')?], false)
    } else {
        let end = rest
            .find(|c: char| c.is_whitespace() || c == ';' || c == '#')
            .unwrap_or(rest.len());
        (&rest[..end], false)
    };
    if !literal && (v.contains('$') || v.contains('`') || v.contains('(')) {
        return None;
    }
    Some(v.to_string())
}

/// shell 配置里的一处 `export`：哪个文件、第几行、哪个变量，和写的值（认得出的话，
/// 见 [`exported_value`]）
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Export {
    pub path: PathBuf,
    pub line: usize,
    pub name: String,
    pub value: Option<String>,
}

/// shell 配置里 export 了这些变量的那些行，连同值。
pub(crate) fn shell_exports_valued(home: &Path, names: &[&str]) -> Vec<Export> {
    let mut out = Vec::new();
    for &(f, fish) in SHELL_FILES {
        let p = crate::paths::under(home, f);
        let Ok(text) = std::fs::read_to_string(&p) else {
            continue;
        };
        for (i, line) in text.lines().enumerate() {
            let set = exported_names(line, fish);
            for n in names {
                if set.contains(n) {
                    out.push(Export {
                        path: p.clone(),
                        line: i + 1,
                        name: n.to_string(),
                        value: exported_value(line, fish, n),
                    });
                }
            }
        }
    }
    out
}

/// shell 配置里 export 了同名变量的那些行。
fn shell_exports(home: &Path, names: &[&str]) -> Vec<(PathBuf, usize, String)> {
    shell_exports_valued(home, names)
        .into_iter()
        .map(|e| (e.path, e.line, e.name))
        .collect()
}

/// 一份优先级更高的文件里，会盖住我们写的那些字段。
///
/// 多数客户端认的是环境变量那一块（Claude Code 的 `env` 块），出现变量名就
/// 算。opencode 逐层**深合并**：更高的那份文件只有写了 `provider.thinkwatch`
/// 或 `providers.thinkwatch` 才会盖住我们写的东西，别的键（`$schema`、别的
/// provider）和我们并存。
fn overriding_fields(c: &Client, text: &str) -> Vec<String> {
    match c.id {
        // 0.1.5 的 `settings.yaml`：`llm-deepseek` 那一节写了 baseURL 才压过补丁
        "dsh" => match crate::yaml::get(text, &["llm-deepseek", "baseURL"]) {
            Ok(Some(_)) => vec!["llm-deepseek.baseURL".to_string()],
            _ => Vec::new(),
        },
        "opencode" => crate::opencode::overriding(text),
        "grok-build" => crate::grok::overriding(text),
        "hermes-agent" => crate::hermes::overriding_env(text),
        _ => c
            .env_vars
            .iter()
            .filter(|v| text.contains(**v))
            .map(|v| v.to_string())
            .collect(),
    }
}

/// Claude Desktop 独有的几条：它不看环境变量，也没有更高优先级的文件，会盖住
/// 我们的是组织托管的配置、应用里换了一份配置、和登录模式。
fn desktop_findings(home: &Path, managed: Option<&str>, adopted: bool) -> Vec<Finding> {
    let mut out = Vec::new();
    if let Some(by) = managed {
        out.push(Finding {
            level: Level::Blocking,
            title: msg!("adopt.diag.claude_desktop.managed" => "Claude Desktop on this computer is managed by an organization"),
            detail: msg!(
                "adopt.diag.claude_desktop.managed.detail", by = by
                => "The managed configuration at {by} takes precedence, and the local configuration is not used."
            ),
            fix: None,
        });
    }
    if !adopted {
        return out;
    }
    if crate::desktop::applied_is_ours(home) != Some(true) {
        let meta = crate::desktop::meta_path(home);
        out.push(Finding {
            level: Level::Blocking,
            title: msg!("adopt.diag.claude_desktop.not_applied" => "Another configuration is in use in Claude Desktop"),
            detail: msg!(
                "adopt.diag.claude_desktop.not_applied.detail",
                path = meta.display()
                => "appliedId in {path} no longer names the ThinkWatch configuration."
            ),
            fix: Some(msg!("adopt.diag.adopt_again" => "Point this client at the gateway again")),
        });
    }
    let off = crate::desktop::not_third_party(home);
    if !off.is_empty() {
        out.push(Finding {
            level: Level::Suspect,
            title: msg!("adopt.diag.claude_desktop.mode" => "Claude Desktop may still open in its usual mode"),
            detail: msg!(
                "adopt.diag.claude_desktop.mode.detail",
                paths = off.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")
                => "deploymentMode in {paths} is not 3p. On the sign-in page, choose to continue with the gateway."
            ),
            fix: None,
        });
    }
    out
}

/// 接管着的 Claude Code 此刻打开着的云服务商开关，每个一条；一个都没有就说一声没有。
///
/// 接管时关掉的，之后又被打开了（`/setup-bedrock` 把 `"1"` 写回 settings.json、shell 配置
/// 里新加了一行而 settings.json 里没有盖住它的空串）：重新接管一次就会再关掉。比
/// settings.json 优先的文件里打开的，要用户自己去改那个文件；组织托管的，本机改不了。
fn cloud_findings(
    c: &Client,
    home: &Path,
    d: &Detected,
    around: &crate::cloud::Around,
    wsl: Option<&WslHome>,
) -> Vec<Finding> {
    use crate::cloud::Where;
    let text = std::fs::read_to_string(&d.real).unwrap_or_default();
    let on = crate::cloud::switches(home, &d.path, &text, &c.shadow_paths(home), around);
    if on.is_empty() {
        return vec![Finding {
            level: Level::Clear,
            title: msg!("adopt.diag.no_cloud", client = c.name => "{client} is not set to connect to a cloud provider directly"),
            detail: msg!("adopt.diag.no_cloud.detail" => "None of the CLAUDE_CODE_USE_* switches is on."),
            fix: None,
        }];
    }
    // WSL 里的文件按 Linux 那一侧的写法说
    let shown = |p: &Path| match wsl {
        Some(w) => w.linux_path(p),
        None => p.display().to_string(),
    };
    on.into_iter()
        .map(|o| {
            let (name, slug) = (o.name, o.cloud.slug());
            // 英文里是那一家的名字；参数给的是词，中文按词表说
            let label = o.cloud.name();
            let title = msg!(
                "adopt.diag.cloud", client = c.name, cloud = slug
                => "{client} is set to connect to {label} directly"
            );
            let again = || Some(msg!("adopt.diag.adopt_again" => "Point this client at the gateway again"));
            let (detail, fix) = match &o.at {
                Where::Settings(p) => (
                    msg!(
                        "adopt.diag.cloud.settings", client = c.name, name = name, path = shown(p)
                        => "{name} in {path} is on, so {client} does not read ANTHROPIC_BASE_URL and never reaches the gateway."
                    ),
                    again(),
                ),
                Where::Shell { path, line } => (
                    msg!(
                        "adopt.diag.cloud.shell", client = c.name, name = name, path = shown(path), line = line
                        => "{path} exports {name} on line {line}, and nothing written here turns it off, so {client} does not read ANTHROPIC_BASE_URL and never reaches the gateway."
                    ),
                    again(),
                ),
                Where::Environment => (
                    msg!(
                        "adopt.diag.cloud.env", client = c.name, name = name
                        => "The environment sets {name}, and nothing written here turns it off, so {client} does not read ANTHROPIC_BASE_URL and never reaches the gateway."
                    ),
                    again(),
                ),
                Where::Above(p) => (
                    msg!(
                        "adopt.diag.cloud.above", client = c.name, name = name, path = shown(p)
                        => "{path} turns on {name} and takes precedence over what is written here, so {client} started in that directory never reaches the gateway."
                    ),
                    Some(msg!("adopt.diag.look_at", path = shown(p) => "Look at {path}")),
                ),
                Where::Managed(p) => (
                    msg!(
                        "adopt.diag.cloud.managed", client = c.name, name = name, path = shown(p)
                        => "{path} is an organization's managed configuration and turns on {name}, so {client} never reaches the gateway."
                    ),
                    None,
                ),
            };
            Finding {
                level: Level::Blocking,
                title,
                detail,
                fix,
            }
        })
        .collect()
}

/// 走一遍优先级链。`project` 是当前项目目录（有的话），`around` 是配置文件以外还要看
/// 的地方（用户环境、组织托管的配置，见 [`crate::cloud::Around`]）。
pub fn diagnose(
    c: &Client,
    home: &Path,
    project: Option<&Path>,
    around: &crate::cloud::Around,
) -> Vec<Finding> {
    diagnose_in(c, home, project, None, around)
}

/// WSL 里的那一份走一遍同样的链。
///
/// 三处和这台电脑上不一样：**进程看不见**（WSL 里的进程不在 Windows 的进程表里，
/// 那一条如实说查不了）；管理策略是那个发行版里的 `/etc/claude-code/`；同名变量
/// 在 WSL 里的 shell 配置里，不在 Windows 的注册表里 —— 路径和 `sed` 命令都写成
/// WSL 终端里能直接用的样子。
pub fn diagnose_wsl(c: &Client, w: &WslHome) -> Vec<Finding> {
    diagnose_in(
        c,
        &w.home,
        None,
        Some(w),
        &crate::cloud::Around::wsl(w, None),
    )
}

fn diagnose_in(
    c: &Client,
    home: &Path,
    project: Option<&Path>,
    wsl: Option<&WslHome>,
    around: &crate::cloud::Around,
) -> Vec<Finding> {
    // 什么时候生效按装着的版本说（opencode v2 自己重载）
    let c = &c.clone().here(home);
    let d = detect_one(c, home);
    let mut out = Vec::new();

    // 一、客户端没重启。**最常见，而且判据便宜得离谱**
    match d.adopted_at_ms {
        Some(_) if wsl.is_some() => out.push(Finding {
            level: Level::Suspect,
            title: msg!(
                "adopt.diag.wsl_process", client = c.name =>
                "Whether {client} was restarted cannot be seen from Windows"
            ),
            detail: msg!(
                "adopt.diag.wsl_process.detail",
                takes_effect = c.takes_effect.slug(),
                => "It runs inside WSL, whose processes are not visible here. A copy started before the change is still on the old configuration. {}",
                c.takes_effect.note()
            ),
            fix: Some(msg!("adopt.diag.restart", client = c.name => "Quit {client} and open it again")),
        }),
        // 进程认不出是它（Qwen Code 跑起来是 node，Hermes Agent 是 Python）：说不准重启过
        // 没有，**如实说查不了**，不说「没在跑」
        Some(_) if c.process.is_empty() && !c.reloads => out.push(Finding {
            level: Level::Suspect,
            title: msg!(
                "adopt.diag.process_unknown", client = c.name =>
                "Whether {client} was restarted cannot be told"
            ),
            detail: msg!(
                "adopt.diag.process_unknown.detail",
                takes_effect = c.takes_effect.slug(),
                => "Its process cannot be told apart from other programs. A copy started before the change is still on the old configuration. {}",
                c.takes_effect.note()
            ),
            fix: Some(msg!("adopt.diag.restart", client = c.name => "Quit {client} and open it again")),
        }),
        // 它自己重读配置（opencode v2）：改之前就在跑的进程也已经换上了新配置，
        // 这时候喊「要重启」是狼来了
        Some(_) if c.reloads => out.push(Finding {
            level: Level::Clear,
            title: msg!("adopt.diag.reloads", client = c.name => "{client} reloads its configuration by itself"),
            detail: msg!("adopt.diag.reloads.detail" => "A running instance picks up the change without a restart."),
            fix: None,
        }),
        Some(at) => {
            let started = running_since(c.process);
            let stale: Vec<_> = started.iter().filter(|s| **s < at).collect();
            if started.is_empty() {
                out.push(Finding {
                    level: Level::Clear,
                    title: msg!("adopt.diag.not_running", client = c.name => "{client} is not running"),
                    detail: msg!("adopt.diag.not_running.detail" => "It reads the new configuration the next time it starts."),
                    fix: None,
                });
            } else if !stale.is_empty() {
                out.push(Finding {
                    level: Level::Blocking,
                    title: msg!("adopt.diag.started_before", client = c.name => "{client} was started before the change"),
                    // `takes_effect` 传的是词表里的那个词，不是那句话本身
                    // —— 句子在两边各写各的，码和词是共同的那部分
                    detail: msg!(
                        "adopt.diag.started_before.detail",
                        count = stale.len(),
                        takes_effect = c.takes_effect.slug(),
                        => "{count} processes were started before the change and are still on the old configuration. {}",
                        c.takes_effect.note()
                    ),
                    fix: Some(msg!("adopt.diag.restart", client = c.name => "Quit {client} and open it again")),
                });
            } else {
                out.push(Finding {
                    level: Level::Clear,
                    title: msg!("adopt.diag.started_after", client = c.name => "{client} was started after the change"),
                    detail: msg!("adopt.diag.started_after.detail" => "It has read the new configuration."),
                    fix: None,
                });
            }
        }
        None => out.push(Finding {
            level: Level::Suspect,
            title: msg!("adopt.diag.not_adopted" => "This client has not been pointed at the gateway"),
            detail: msg!("adopt.diag.not_adopted.detail", path = d.real.display() => "{path} carries no record."),
            fix: None,
        }),
    }

    // 二、优先级更高的文件里有残留（cc-switch #6828）
    if d.shadows.is_empty() {
        out.push(Finding {
            level: Level::Clear,
            title: msg!("adopt.diag.no_shadow" => "Nothing takes precedence over this file"),
            detail: if c.shadowed_by.is_empty() {
                msg!("adopt.diag.no_shadow.none" => "This client has no configuration file that takes precedence.")
            } else {
                let there: Vec<_> = c
                    .shadowed_by
                    .iter()
                    .filter(|l| l.resolve(home).exists())
                    .map(|l| l.shown())
                    .collect();
                let files = c.shadowed_by.iter().map(|l| l.shown()).collect::<Vec<_>>().join(", ");
                if there.is_empty() {
                    msg!("adopt.diag.no_shadow.absent", files = files => "{files} does not exist.")
                } else {
                    msg!("adopt.diag.no_shadow.unset", files = there.join(", ") => "{files} exists, and sets none of the fields written here.")
                }
            },
            fix: None,
        });
    } else {
        for s in &d.shadows {
            let text = std::fs::read_to_string(s).unwrap_or_default();
            let hits = overriding_fields(c, &text);
            // oh-my-pi 只读在的第一个文件：它在，这里写的就整个没人读，不看里面写了什么
            let whole = c.reads_first_only();
            out.push(Finding {
                level: if hits.is_empty() && !whole {
                    Level::Suspect
                } else {
                    Level::Blocking
                },
                title: msg!(
                    "adopt.diag.shadowed",
                    path = s.display()
                    => "{path} takes precedence over what was written here"
                ),
                detail: if whole {
                    msg!(
                        "adopt.diag.shadowed.whole_file", client = c.name
                        => "{client} reads only this file when it exists, so nothing written here is used."
                    )
                } else if hits.is_empty() {
                    msg!("adopt.diag.shadowed.no_fields" => "The file exists, but carries none of the fields in question.")
                } else {
                    msg!(
                        "adopt.diag.shadowed.fields",
                        fields = hits.join(", ")
                        => "The file carries {fields}, which overrides what was written here."
                    )
                },
                fix: Some(msg!("adopt.diag.look_at_fields", path = s.display() => "Look at those fields in {path}")),
            });
        }
    }

    // 二之二、Hermes Agent 粘住了别的 profile：不带 `-p` 启动时读的是那个 profile 的配置，
    // 写在默认 profile 里的这一份它根本不看
    if c.id == "hermes-agent"
        && let Some(dir) = d.path.parent()
        && let Some(p) = crate::hermes::active_profile(dir)
    {
        let sticky = dir.join("active_profile");
        out.push(Finding {
            level: Level::Blocking,
            title: msg!(
                "adopt.diag.hermes_agent.active_profile", profile = p.clone() =>
                "Hermes Agent is set to use the {profile} profile"
            ),
            detail: msg!(
                "adopt.diag.hermes_agent.active_profile.detail",
                path = sticky.display(),
                profile = p
                => "{path} names {profile}, so Hermes Agent started without -p reads that profile's configuration rather than the one written here."
            ),
            fix: Some(msg!(
                "adopt.diag.hermes_agent.use_default" =>
                "hermes profile use default"
            )),
        });
    }

    // 三、项目级配置盖住了用户级
    if let Some(proj) = project {
        // 只有跟着 home 走的那几种说得上「项目里有一份同名的」；XDG 目录下的
        // 全局配置在项目里没有对应的位置。Qwen Code 的家目录跟着 `QWEN_HOME` 走，项目里那一份
        // 照旧是 `.qwen/settings.json`，同样压过用户级的
        let local = c.config[0]
            .home_rel()
            .or(match c.id {
                "qwen-code" => Some(".qwen/settings.json"),
                _ => None,
            })
            .map(|r| crate::paths::under(proj, r));
        if let Some(local) = local.filter(|p| p.exists()) {
            out.push(Finding {
                level: Level::Suspect,
                title: msg!("adopt.diag.project_config" => "This project has a configuration file of the same name"),
                detail: msg!(
                    "adopt.diag.project_config.detail",
                    path = local.display()
                    => "{path} overrides the user-level configuration."
                ),
                fix: Some(msg!("adopt.diag.look_at", path = local.display() => "Look at {path}")),
            });
        }
    }

    // 四、管理策略文件。**最高优先级，压过一切**
    //
    // `managed-settings.json` 和 `managed-settings.d/` 里的分片合起来是同一个
    // 来源：先读前者，再按字母序合并分片，同一个键后读的赢。每个文件各报
    // 一条 —— 用户要去改的是具体哪一个文件。
    if c.id == "claude-code" {
        let (managed, dropins) = match wsl {
            Some(w) => {
                let m = w.managed_settings();
                let d = m
                    .parent()
                    .map(|p| crate::paths::dropins_in(&p.join("managed-settings.d")))
                    .unwrap_or_default();
                (m, d)
            }
            None => (
                crate::paths::managed_settings(),
                crate::paths::managed_settings_dropins(),
            ),
        };
        let level = |p: &Path| {
            let text = std::fs::read_to_string(p).unwrap_or_default();
            if overriding_fields(c, &text).is_empty() {
                Level::Suspect
            } else {
                Level::Blocking
            }
        };
        // WSL 里的文件按 Linux 那一侧的写法说，不说 `\\wsl.localhost\…`
        let shown = |p: &Path| match wsl {
            Some(w) => w.linux_path(p),
            None => p.display().to_string(),
        };
        if managed.exists() {
            out.push(Finding {
                level: level(&managed),
                title: msg!("adopt.diag.managed" => "This machine has a managed-policy file"),
                detail: msg!("adopt.diag.managed.detail", path = shown(&managed) => "{path} takes precedence over everything else, including the user's own configuration."),
                fix: None,
            });
        }
        for p in &dropins {
            out.push(Finding {
                level: level(p),
                title: msg!("adopt.diag.managed_dropin" => "This machine has a managed-policy drop-in file"),
                detail: msg!(
                    "adopt.diag.managed_dropin.detail", path = shown(p)
                    => "{path} is merged after managed-settings.json; like it, it takes precedence over everything else, including the user's own configuration."
                ),
                fix: None,
            });
        }
        if !managed.exists() && dropins.is_empty() {
            out.push(Finding {
                level: Level::Clear,
                title: msg!("adopt.diag.no_managed" => "This machine has no managed-policy file"),
                detail: msg!("adopt.diag.no_managed.detail" => "There is no managed-policy file taking precedence over everything else."),
                fix: None,
            });
        }
    }

    // 四之二、Claude Desktop：托管配置、正在用的是不是我们那一份、登录模式
    if c.id == crate::desktop::ID {
        out.extend(desktop_findings(
            home,
            d.managed.as_deref(),
            d.adopted_at_ms.is_some(),
        ));
    }

    // 五、别处设了同名的环境变量
    let exports = match wsl {
        Some(w) => wsl_env_conflicts(w, c.env_vars),
        None => env_conflicts(home, c.env_vars),
    };
    if exports.is_empty() {
        let (clear_title, clear_detail) = match wsl {
            Some(_) => shell_files_clear(),
            None => nothing_else_sets_it(),
        };
        out.push(Finding {
            level: Level::Clear,
            title: clear_title,
            detail: clear_detail,
            fix: None,
        });
    } else {
        for EnvConflict {
            title,
            fix,
            overrides,
        } in exports
        {
            // **同一条发现，对不同客户端的结论相反。**不区分的话就会
            // 给出一条错误的诊断。
            let (level, detail) = if c.config_beats_env {
                (
                    Level::Suspect,
                    msg!(
                        "adopt.diag.shell_export.harmless",
                        client = c.name
                        => "It does not affect {client}, whose configuration file takes precedence, but it does affect every client that reads the environment."
                    ),
                )
            } else {
                (Level::Blocking, overrides(c.name))
            };
            out.push(Finding {
                level,
                title,
                detail,
                fix: Some(fix),
            });
        }
    }

    // 五之二、Claude Code 的云服务商开关。**打开着它就不看 `ANTHROPIC_BASE_URL`**，接管
    // 写的地址形同虚设（见 [`crate::cloud`]）。没接管的不说：接管时自会关掉它
    if c.id == "claude-code" && d.adopted_at_ms.is_some() {
        out.extend(cloud_findings(c, home, &d, around, wsl));
    }

    // 六、我们写的字段被别的工具改回去了
    match (&d.adopted_at_ms, &d.endpoint) {
        (Some(_), None) => out.push(Finding {
            level: Level::Blocking,
            title: msg!("adopt.diag.fields_gone" => "The fields written here are no longer in the configuration"),
            detail: msg!(
                "adopt.diag.fields_gone.detail",
                path = d.real.display()
                => "{path} no longer carries the endpoint that was written here; something else may have changed it."
            ),
            fix: Some(msg!("adopt.diag.adopt_again" => "Point this client at the gateway again")),
        }),
        (Some(_), Some(ep)) => out.push(Finding {
            level: Level::Clear,
            title: msg!("adopt.diag.endpoint_ok" => "The endpoint in the configuration is the one written here"),
            detail: msg!("adopt.diag.endpoint_ok.detail", endpoint = ep => "It points at {endpoint}."),
            fix: None,
        }),
        _ => {}
    }

    // **静态扫描证明不了「生效了」。**这句话必须留在结论里，否则一屏
    // 绿色的「查过了没问题」会让人以为已经确认过。
    out.push(Finding {
        level: Level::Suspect,
        title: msg!("adopt.diag.static_only" => "Everything above is a static check"),
        detail: msg!("adopt.diag.static_only.detail" => "A static check cannot tell whether the configuration is actually in use. Only a real request from this client settles that."),
        fix: None,
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(id: &str) -> Client {
        adoptable().into_iter().find(|c| c.id == id).unwrap()
    }

    #[test]
    #[cfg(not(windows))]
    fn etime_parses_every_shape_ps_emits() {
        assert_eq!(parse_etime("05:12"), Some(5 * 60 + 12));
        assert_eq!(parse_etime("01:05:12"), Some(3600 + 5 * 60 + 12));
        assert_eq!(
            parse_etime("09-14:11:52"),
            Some(9 * 86400 + 14 * 3600 + 11 * 60 + 52)
        );
        assert_eq!(parse_etime("垃圾"), None);
    }

    #[test]
    #[cfg(not(windows))]
    fn a_commented_out_export_is_not_reported() {
        // 漏掉这个判断就会天天误报，而误报几次之后真正该看的那一次
        // 也不会被看。
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join(".zshrc"),
            "# export ANTHROPIC_BASE_URL=https://old\nexport PATH=/usr/bin\n",
        )
        .unwrap();
        assert!(shell_exports(d.path(), &["ANTHROPIC_BASE_URL"]).is_empty());
    }

    #[test]
    #[cfg(not(windows))]
    fn a_real_export_is_reported_with_its_line_number() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join(".zshrc"),
            "x=1\ny=2\nexport ANTHROPIC_BASE_URL=https://old\n",
        )
        .unwrap();
        let hits = shell_exports(d.path(), &["ANTHROPIC_BASE_URL"]);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].1, 3, "行号错了，那条 sed 命令就会删错行");
    }

    #[test]
    #[cfg(not(windows))]
    fn the_same_shell_export_is_blocking_for_codex_but_only_a_note_for_claude_code() {
        // Claude Code 的 env 块会盖住 shell 的 export，Codex 不会。
        // **同一条发现，两个相反的结论。**
        let d = tempfile::tempdir().unwrap();
        let home = d.path();
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::write(
            home.join(".zshrc"),
            "export ANTHROPIC_BASE_URL=https://old\nexport OPENAI_API_KEY=sk-old\nexport OPENAI_BASE_URL=https://old\n",
        )
        .unwrap();

        let cc = diagnose(
            &c("claude-code"),
            home,
            None,
            &crate::cloud::Around::default(),
        );
        let f = cc
            .iter()
            .find(|f| f.title.text.contains("ANTHROPIC_BASE_URL"))
            .unwrap();
        assert_eq!(f.level, Level::Suspect, "{:?}", f);
        assert!(f.detail.text.contains("takes precedence"), "{}", f.detail);

        let cx = diagnose(&c("codex"), home, None, &crate::cloud::Around::default());
        let f = cx
            .iter()
            .find(|f| f.title.text.contains("OPENAI_API_KEY"))
            .unwrap();
        assert_eq!(f.level, Level::Blocking, "{:?}", f);
        // Codex 2026-04 起不读 OPENAI_BASE_URL：那一行和它无关
        assert!(
            !cx.iter().any(|f| f.title.text.contains("OPENAI_BASE_URL")),
            "{cx:?}"
        );
    }

    #[test]
    fn a_clean_machine_still_says_something_rather_than_showing_nothing() {
        // 没风险的时候要说「安全」，而不是让这一项消失。
        let d = tempfile::tempdir().unwrap();
        let out = diagnose(
            &c("claude-code"),
            d.path(),
            None,
            &crate::cloud::Around::default(),
        );
        assert!(out.iter().any(|f| f.level == Level::Clear), "{out:?}");
        assert!(out.len() >= 4, "查了几条就该说几条：{out:?}");
    }

    #[test]
    fn the_report_never_claims_a_static_check_proves_it_works() {
        // 优先级链有五层。一屏绿色不等于「生效了」。
        let d = tempfile::tempdir().unwrap();
        let out = diagnose(
            &c("claude-code"),
            d.path(),
            None,
            &crate::cloud::Around::default(),
        );
        assert!(
            out.iter().any(|f| f.detail.text.contains("real request")),
            "结论里没留下这句话：{out:?}"
        );
    }

    #[test]
    #[cfg(not(windows))]
    fn the_fix_is_a_command_we_hand_over_not_one_we_run() {
        // 报告是我们的职责，修改是他的权利。
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(".zshrc"), "export OPENAI_API_KEY=sk-old\n").unwrap();
        let out = diagnose(
            &c("codex"),
            d.path(),
            None,
            &crate::cloud::Around::default(),
        );
        let f = out
            .iter()
            .find(|f| f.title.text.contains("OPENAI_API_KEY"))
            .unwrap();
        let fix = &f.fix.as_ref().unwrap().text;
        // 各平台自己那个 sed 的写法，见 `delete_line`
        if cfg!(target_os = "macos") {
            assert!(fix.starts_with("sed -i '' '1d' "), "{fix}");
        } else {
            assert!(fix.starts_with("sed -i '1d' "), "{fix}");
        }
        // 文件还在，我们没动它
        assert!(d.path().join(".zshrc").exists());
        assert!(
            std::fs::read_to_string(d.path().join(".zshrc"))
                .unwrap()
                .contains("export")
        );
    }

    /// Linux 上 `ps` 真实吐出来的样子：右对齐的 pid、`etime`、15 字节以内的
    /// 进程名（不带路径）。
    #[test]
    #[cfg(not(windows))]
    fn linux_ps_lines_are_read_as_names() {
        let lines = [
            "      1 12-03:04:05 systemd",
            "   2141    01:02:03 zed-editor",
            "   2230       05:12 claude",
            "   2301       00:09 node",
            "   2302       00:09 codex",
            "   2400       00:30 codex-x86_64-un",
            "   2500       00:30 opencode",
            "   2600       00:30 aider",
            "   2700       00:30 zeitgeist-daemon",
        ];
        let parsed: Vec<_> = lines.iter().filter_map(|l| parse_ps_line(l)).collect();
        assert_eq!(parsed.len(), lines.len());
        assert_eq!(parsed[0], (12 * 86400 + 3 * 3600 + 4 * 60 + 5, "systemd"));
        assert_eq!(parsed[1], (3600 + 2 * 60 + 3, "zed-editor"));
        let hits = |m: &[&str]| {
            parsed
                .iter()
                .filter(|(_, n)| is_one_of(n, m))
                .map(|(_, n)| *n)
                .collect::<Vec<_>>()
        };
        let by = |id: &str| adoptable().into_iter().find(|c| c.id == id).unwrap();
        assert_eq!(hits(by("claude-code").process), ["claude"]);
        // npm 装的 codex：node 包装层不算，它起的原生进程算；截断的三元组名也算
        assert_eq!(hits(by("codex").process), ["codex", "codex-x86_64-un"]);
        assert_eq!(hits(by("opencode").process), ["opencode"]);
        assert_eq!(hits(by("aider").process), ["aider"]);
        if cfg!(target_os = "linux") {
            // 「Zed」大写认不出 Linux 上的编辑器，「zed」包含又会认下 zeitgeist
            assert_eq!(hits(by("zed").process), ["zed-editor"]);
        }
    }

    /// Windows 的进程名是可执行文件的文件名。**认名字本身，不认「里面有这几个字母」**：
    /// `TombRaider.exe` 不是 Aider；Claude Desktop 和 Claude Code 只差一个大写字母
    #[test]
    fn a_windows_executable_is_matched_by_its_own_name() {
        let by = |id: &str| adoptable().into_iter().find(|c| c.id == id).unwrap();
        let is = |exe: &str, id: &str| by(id).process.iter().any(|m| exe_matches(exe, m));
        for (exe, id) in [
            ("aider.exe", "aider"),
            ("aider.EXE", "aider"),
            ("aider", "aider"),
            ("claude.exe", "claude-code"),
            ("Claude.exe", "claude-desktop"),
            ("codex.exe", "codex"),
            ("codex-x86_64-pc-windows-msvc.exe", "codex"),
            ("opencode.exe", "opencode"),
            ("dsh.exe", "dsh"),
        ] {
            assert!(is(exe, id), "{exe} 该认作 {id}");
        }
        for (exe, id) in [
            ("TombRaider.exe", "aider"),
            ("raider.exe", "aider"),
            ("Claude.exe", "claude-code"),
            ("claude.exe", "claude-desktop"),
            ("myclaude.exe", "claude-code"),
            ("codexbar.exe", "codex"),
            ("node.exe", "codex"),
        ] {
            assert!(!is(exe, id), "{exe} 不是 {id}");
        }
        // 表里 Zed 的标记按平台不同；Windows 上是 `Zed`，它的命令行前端 `zed.exe` 不算
        assert!(exe_matches("Zed.exe", "Zed"));
        assert!(!exe_matches("zed.exe", "Zed"));
        assert!(!exe_matches("中文.exe", "aider"), "多字节的名字不该切坏");
    }

    /// macOS 的 `comm` 是完整路径，可以带空格。
    #[test]
    #[cfg(not(windows))]
    fn macos_ps_lines_are_read_as_names() {
        let l = "11315    19:42:58 /Users/u/Library/Application Support/Claude/claude-code/2.1.280/claude.app/Contents/MacOS/claude";
        assert_eq!(parse_ps_line(l), Some((19 * 3600 + 42 * 60 + 58, "claude")));
        let l = "48711    06:13:11 /Applications/Claude.app/Contents/Frameworks/Claude Helper (Renderer).app/Contents/MacOS/Claude Helper (Renderer)";
        assert_eq!(parse_ps_line(l).unwrap().1, "Claude Helper (Renderer)");
        let l = "  900  1-00:00:00 /Applications/Zed.app/Contents/MacOS/zed";
        let (_, name) = parse_ps_line(l).unwrap();
        if cfg!(target_os = "macos") {
            let zed = adoptable().into_iter().find(|c| c.id == "zed").unwrap();
            assert!(is_one_of(name, zed.process), "{name}");
        }
        assert_eq!(parse_ps_line("垃圾"), None);
        assert_eq!(parse_ps_line(""), None);
    }

    /// bash 用户：`.bashrc`、`.bash_profile`、`.profile` 都在看的范围里。
    #[test]
    #[cfg(not(windows))]
    fn bash_files_are_checked() {
        for f in [".bashrc", ".bash_profile", ".bash_login", ".profile"] {
            let d = tempfile::tempdir().unwrap();
            std::fs::write(d.path().join(f), "export OPENAI_BASE_URL=https://old\n").unwrap();
            let hits = shell_exports(d.path(), &["OPENAI_BASE_URL"]);
            assert_eq!(hits.len(), 1, "{f}");
        }
    }

    /// 按变量名整个比：名字相近的、只是被引用的，都不算。
    #[test]
    #[cfg(not(windows))]
    fn only_a_real_export_of_that_exact_name_counts() {
        assert_eq!(exported_names("export A=1 B=2", false), ["A", "B"]);
        assert_eq!(
            exported_names("  export OPENAI_API_KEY", false),
            ["OPENAI_API_KEY"]
        );
        assert_eq!(
            exported_names("export OPENAI_BASE_URL_OLD=x", false),
            ["OPENAI_BASE_URL_OLD"]
        );
        assert!(exported_names("echo $OPENAI_BASE_URL", false).is_empty());
        assert!(exported_names("OPENAI_BASE_URL=x", false).is_empty());
        assert!(exported_names("# export OPENAI_BASE_URL=x", false).is_empty());
        // bash 里的 `set -x` 是打开命令回显，不是导出
        assert!(exported_names("set -x OPENAI_BASE_URL x", false).is_empty());
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join(".bashrc"),
            "export OPENAI_BASE_URL_OLD=x\necho $OPENAI_BASE_URL\n",
        )
        .unwrap();
        assert!(shell_exports(d.path(), &["OPENAI_BASE_URL"]).is_empty());
    }

    /// fish 的导出是 `set` 加导出标志；没有导出标志的、删掉变量的都不算。
    #[test]
    #[cfg(not(windows))]
    fn fish_set_is_read_by_its_flags() {
        for l in [
            "set -x OPENAI_BASE_URL https://old",
            "set -gx OPENAI_BASE_URL https://old",
            "set -Ux OPENAI_BASE_URL https://old",
            "set --export OPENAI_BASE_URL https://old",
            "set -g -x OPENAI_BASE_URL https://old",
        ] {
            assert_eq!(exported_names(l, true), ["OPENAI_BASE_URL"], "{l}");
        }
        for l in [
            "set -g OPENAI_BASE_URL https://old",
            "set OPENAI_BASE_URL https://old",
            "set -e OPENAI_BASE_URL",
            "set -ex OPENAI_BASE_URL",
            "# set -gx OPENAI_BASE_URL https://old",
            "export OPENAI_BASE_URL=https://old",
        ] {
            assert!(exported_names(l, true).is_empty(), "{l}");
        }
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join(".config/fish/config.fish");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, "set -g X 1\nset -gx OPENAI_BASE_URL https://old\n").unwrap();
        let hits = shell_exports(d.path(), &["OPENAI_BASE_URL"]);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].1, 2);
    }

    /// 项目里的同名配置只对跟着 home 走的客户端说得通。
    #[test]
    fn a_project_copy_is_only_looked_for_where_it_means_something() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        let proj = d.path().join("proj");
        std::fs::create_dir_all(proj.join(".config/opencode")).unwrap();
        std::fs::write(proj.join(".config/opencode/opencode.json"), "{}").unwrap();
        std::fs::create_dir_all(proj.join(".codex")).unwrap();
        std::fs::write(proj.join(".codex/config.toml"), "").unwrap();
        let has = |id: &str| {
            diagnose(&c(id), &home, Some(&proj), &crate::cloud::Around::default())
                .iter()
                .any(|f| f.title.code == "adopt.diag.project_config")
        };
        assert!(has("codex"));
        assert!(!has("opencode"));
    }

    fn adopt(id: &str, home: &Path, backups: &Path) {
        let gw = crate::clients::Gateway {
            base: "http://127.0.0.1:8080".into(),
            key: None,
            models: vec!["m".into()],
        };
        let p =
            crate::plan::plan_adopt(&c(id), home, &gw, &crate::cloud::Around::default()).unwrap();
        crate::plan::apply(&c(id), &p, backups).unwrap();
    }

    /// 接管之后 Bedrock 的开关又被打开了（`/setup-bedrock` 把 "1" 写回 settings.json）：
    /// 请求根本到不了网关，这是原因本身；重新接管一次就会再关掉。没打开的说一声没有
    #[test]
    fn a_switch_turned_back_on_after_the_takeover_is_the_reason() {
        let d = tempfile::tempdir().unwrap();
        let (home, backups) = (d.path().join("home"), d.path().join("b"));
        let settings = home.join(".claude/settings.json");
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(&settings, r#"{"env": {"CLAUDE_CODE_USE_BEDROCK": "1"}}"#).unwrap();
        adopt("claude-code", &home, &backups);
        let none = crate::cloud::Around::default();
        let clear = diagnose(&c("claude-code"), &home, None, &none);
        assert!(
            clear
                .iter()
                .any(|f| f.title.code == "adopt.diag.no_cloud" && f.level == Level::Clear),
            "{clear:?}"
        );

        let text = std::fs::read_to_string(&settings).unwrap();
        let back = crate::json::set(
            &text,
            &["env", "CLAUDE_CODE_USE_BEDROCK"],
            &crate::json::Val::s("1"),
        )
        .unwrap();
        std::fs::write(&settings, back).unwrap();
        let out = diagnose(&c("claude-code"), &home, None, &none);
        let f = out
            .iter()
            .find(|f| f.title.code == "adopt.diag.cloud")
            .expect("没报又打开的开关");
        assert_eq!(f.level, Level::Blocking);
        assert_eq!(f.detail.code, "adopt.diag.cloud.settings");
        assert_eq!(f.title.arg("cloud"), "bedrock");
        assert_eq!(
            f.fix.as_ref().map(|m| m.code.as_str()),
            Some("adopt.diag.adopt_again")
        );
    }

    /// 没接管的不说开关的事：接管时自会关掉它
    #[test]
    fn a_client_not_taken_over_says_nothing_about_the_switches() {
        let d = tempfile::tempdir().unwrap();
        let settings = d.path().join(".claude/settings.json");
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(&settings, r#"{"env": {"CLAUDE_CODE_USE_BEDROCK": "1"}}"#).unwrap();
        let out = diagnose(
            &c("claude-code"),
            d.path(),
            None,
            &crate::cloud::Around::default(),
        );
        assert!(
            !out.iter()
                .any(|f| f.title.code.starts_with("adopt.diag.") && f.title.code.contains("cloud")),
            "{out:?}"
        );
    }

    /// WSL 里的那一份：进程如实说看不见；同名变量从 WSL 的 shell 配置里找，
    /// 给的是 WSL 终端里能直接执行的 GNU sed 和 Linux 路径；管理策略看那个发行版的 `/etc`。
    #[test]
    fn a_wsl_copy_is_diagnosed_in_linux_terms() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("Ubuntu");
        std::fs::create_dir_all(root.join("etc/claude-code")).unwrap();
        std::fs::write(
            root.join("etc/passwd"),
            "u:x:1000:1000::/home/u:/bin/bash\n",
        )
        .unwrap();
        std::fs::write(root.join("etc/claude-code/managed-settings.json"), "{}").unwrap();
        std::fs::create_dir_all(root.join("home/u/.claude")).unwrap();
        std::fs::create_dir_all(root.join("home/u/.codex")).unwrap();
        std::fs::write(
            root.join("home/u/.bashrc"),
            "# x\nexport OPENAI_API_KEY=sk-x\n",
        )
        .unwrap();
        let w = crate::wsl::WslHome::read(
            crate::wsl::Distro {
                name: "Ubuntu".into(),
                version: 2,
                uid: 1000,
            },
            root,
        )
        .unwrap();
        adopt("codex", &w.home, &d.path().join("b"));

        let f = diagnose_wsl(&c("codex"), &w);
        assert!(f.iter().any(|f| f.title.code == "adopt.diag.wsl_process"));
        assert!(
            !f.iter()
                .any(|f| f.title.code.starts_with("adopt.diag.started"))
        );
        let export = f
            .iter()
            .find(|f| f.title.code == "adopt.diag.shell_export")
            .expect("WSL 里的 .bashrc 要查");
        assert_eq!(export.level, Level::Blocking);
        assert_eq!(export.title.arg("path"), "/home/u/.bashrc");
        let fix = export.fix.as_ref().unwrap();
        assert_eq!(fix.code, "adopt.diag.delete_line_gnu");
        assert_eq!(fix.text, "sed -i '2d' /home/u/.bashrc");

        let cc = diagnose_wsl(&c("claude-code"), &w);
        let managed = cc
            .iter()
            .find(|f| f.title.code == "adopt.diag.managed")
            .unwrap();
        assert_eq!(
            managed.detail.arg("path"),
            "/etc/claude-code/managed-settings.json"
        );
        // 没接管的不说进程的事
        assert!(!cc.iter().any(|f| f.title.code == "adopt.diag.wsl_process"));
        // 手动配置的文件写成 WSL 里的样子
        let steps = c("claude-code").manual_steps_wsl(&w);
        assert_eq!(steps[0].arg("file"), "~/.claude/settings.json");
    }

    /// 进程认不出是它的客户端（Qwen Code 跑起来是 node）：说查不了，不说「没在跑」；
    /// 项目里的 `.qwen/settings.json` 照样算「项目级配置」
    #[test]
    fn a_client_whose_process_cannot_be_told_apart_says_so() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        let proj = d.path().join("proj");
        std::fs::create_dir_all(proj.join(".qwen")).unwrap();
        std::fs::write(proj.join(".qwen/settings.json"), "{}").unwrap();
        adopt("qwen-code", &home, &d.path().join("b"));
        let out = diagnose(
            &c("qwen-code"),
            &home,
            Some(&proj),
            &crate::cloud::Around::default(),
        );
        let f = out
            .iter()
            .find(|f| f.title.code == "adopt.diag.process_unknown")
            .expect("没说查不了");
        assert_eq!(f.level, Level::Suspect);
        assert!(
            !out.iter().any(|f| f.title.code == "adopt.diag.not_running"),
            "{out:?}"
        );
        assert!(
            out.iter()
                .any(|f| f.title.code == "adopt.diag.project_config"),
            "{out:?}"
        );
    }

    /// 刚装好的 opencode 自己建的是 `opencode.jsonc`：写进它，而不是另起一份
    /// 会被它盖住的 `opencode.json`，也不为那一行 `$schema` 报「被盖住」。
    #[test]
    fn opencode_is_written_where_opencode_itself_writes() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        let jsonc = crate::paths::OPENCODE_CONFIGS[0].resolve(&home);
        std::fs::create_dir_all(jsonc.parent().unwrap()).unwrap();
        std::fs::write(
            &jsonc,
            "{\n  \"$schema\": \"https://opencode.ai/config.json\"\n}",
        )
        .unwrap();
        adopt("opencode", &home, &d.path().join("b"));

        assert_eq!(c("opencode").config_path(&home), jsonc);
        assert!(std::fs::read_to_string(&jsonc).unwrap().contains("baseURL"));
        assert!(!crate::paths::OPENCODE_CONFIGS[1].resolve(&home).exists());
        let got = detect_one(&c("opencode"), &home);
        assert!(got.shadows.is_empty(), "{:?}", got.shadows);
        assert!(got.adopted_at_ms.is_some());
    }

    /// 接管之后用户才建了 `opencode.jsonc`：仍然认原来那一份（记录和原文在
    /// 它旁边），并且说出更高的那份盖住了什么。
    #[test]
    fn a_later_opencode_jsonc_is_reported_as_taking_precedence() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        let json = crate::paths::OPENCODE_CONFIGS[1].resolve(&home);
        let jsonc = crate::paths::OPENCODE_CONFIGS[0].resolve(&home);
        std::fs::create_dir_all(json.parent().unwrap()).unwrap();
        std::fs::write(&json, "{}\n").unwrap();
        adopt("opencode", &home, &d.path().join("b"));
        assert_eq!(c("opencode").config_path(&home), json);

        let shadow = |jsonc_text: &str| {
            std::fs::write(&jsonc, jsonc_text).unwrap();
            assert_eq!(c("opencode").config_path(&home), json, "换了文件就还原不了");
            diagnose(
                &c("opencode"),
                &home,
                None,
                &crate::cloud::Around::default(),
            )
            .into_iter()
            .find(|f| f.title.code == "adopt.diag.shadowed")
            .expect("没报被盖住")
        };
        // 别的键和我们并存，只是提一句
        let f = shadow("{ // 我的\n  \"theme\": \"x\" }");
        assert_eq!(f.level, Level::Suspect);
        assert_eq!(f.detail.code, "adopt.diag.shadowed.no_fields");
        // 写了同名 provider 的，才真的盖住
        let f = shadow("{ \"provider\": { \"thinkwatch\": { \"options\": {} } } }");
        assert_eq!(f.level, Level::Blocking);
        assert_eq!(f.detail.arg("fields"), "provider.thinkwatch");
    }

    #[test]
    fn detection_reads_the_endpoint_from_the_file_not_from_our_own_record() {
        // 「我们写过」和「现在还是那样」是两回事 —— 第六种原因就是
        // 「被别的工具改回去了」。
        let d = tempfile::tempdir().unwrap();
        let home = d.path();
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        std::fs::write(
            home.join(".claude/settings.json"),
            r#"{"env":{"ANTHROPIC_BASE_URL":"http://127.0.0.1:8080"}}"#,
        )
        .unwrap();
        let got = detect_one(&c("claude-code"), home);
        assert!(got.installed);
        assert_eq!(got.endpoint.as_deref(), Some("http://127.0.0.1:8080"));
        assert_eq!(got.adopted_at_ms, None, "没有旁文件就不算接管过");
    }

    #[test]
    fn a_client_that_is_not_installed_is_reported_as_such() {
        let d = tempfile::tempdir().unwrap();
        let all = detect(d.path());
        assert!(
            all.iter().all(|x| !x.installed),
            "空目录里不该检测出任何客户端"
        );
        assert_eq!(all.len(), adoptable().len());
    }

    /// **每一条诊断都要带码。**
    ///
    /// 这一屏是「为什么没生效」的答案，漏一个码不会报错，只会让中文
    /// 界面上那一行悄悄变成英文。走一遍每个客户端，把能走到的分支
    /// 都过一次。
    #[test]
    fn every_finding_carries_a_code() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path();
        // 让「有配置文件」「有残留」「shell 里 export 了」这几条都成立
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        std::fs::write(
            home.join(".claude/settings.local.json"),
            r#"{"env":{"ANTHROPIC_BASE_URL":"https://old"}}"#,
        )
        .unwrap();
        std::fs::write(
            home.join(".zshrc"),
            "export ANTHROPIC_BASE_URL=https://old
",
        )
        .unwrap();
        let mut n = 0;
        for c in adoptable() {
            for f in diagnose(&c, home, Some(home), &crate::cloud::Around::default()) {
                n += 1;
                assert!(!f.title.code.is_empty(), "{}：「{}」没有码", c.id, f.title);
                assert!(
                    !f.detail.code.is_empty(),
                    "{}：「{}」没有码",
                    c.id,
                    f.detail
                );
                assert!(
                    !f.title.text.is_empty(),
                    "{}：{} 没有英文原句",
                    c.id,
                    f.title.code
                );
                if let Some(fix) = &f.fix {
                    assert!(!fix.code.is_empty(), "{}：「{fix}」没有码", c.id);
                }
            }
        }
        assert!(n > 10, "只走到 {n} 条，分支没覆盖到");
    }
}
