//! 接管、还原、诊断：**在这台机器上做，不经过 core。**
//!
//! 这是全应用唯一会写用户其他软件配置的地方，所以形状也是刻意的：
//! **算一份改动和落盘是两步**，中间必须夹一次人的确认。一个「一步接管」的
//! 入口会顺手到没有人记得展示 diff。
//!
//! 这一层只要 core 回答两件事，都由调用方问好了递进来（[`Gateway`]）：客户端
//! 该连哪个网关，和有哪几把网关密钥。**密钥由 core 发放**（`POST /clients/{id}/key`），
//! 这里不写 config.yaml。连着的是哪个 core，这里不关心 —— 改的总是这台机器上的文件。

use std::collections::BTreeMap;
use std::path::Path;

use tw_adopt::clients::{self, Client, ModelCard};
use tw_adopt::cloud::Around;
use tw_adopt::{detect, plan};
use tw_api::ClientView;
use tw_types::{Msg, msg};

use crate::wire;

/// 接管要从 core 那里知道的两件事。
pub struct Gateway {
    /// 客户端该连的地址，形如 `http://127.0.0.1:8788`。**不是监听地址**：
    /// `0.0.0.0` 是「我在所有网卡上听」，填进客户端配置里，客户端会去连一个
    /// 不存在的主机
    pub base: String,
    /// config.yaml 里的网关密钥（`GET /keys`：明文、为谁生成的、哪把是默认的、
    /// 最后一次用在什么时候）
    pub keys: Vec<ClientView>,
}

impl Gateway {
    /// 为这个客户端留着的那把（取消接管之后它还在）
    fn key_of(&self, client: &str) -> Option<&ClientView> {
        self.keys
            .iter()
            .find(|k| k.client.as_deref() == Some(client))
    }
}

/// 能接管的客户端，带着用户为这台电脑上的它们换过的配置文件（见 [`super::locations`]）。
/// WSL 里的、测试用的临时目录，给的都是表里原样的那一份。
pub fn all(home: &Path) -> Vec<Client> {
    let moved = super::locations::moved(home);
    clients::adoptable()
        .into_iter()
        .map(|mut c| {
            c.custom_config = moved.get(c.id).and_then(|p| p.config.clone());
            c
        })
        .collect()
}

/// 认得的、能接管的那一个，带着用户指定的配置文件（见 [`all`]）。
pub fn find(id: &str, home: &Path) -> Result<Client, Msg> {
    all(home)
        .into_iter()
        .find(|c| c.id == id)
        .ok_or_else(|| unknown(id))
}

/// 认得的客户端：能接管的，加上只能手动配置的。为它准备专用密钥之前先问这个 ——
/// core 发密钥时不认客户端，认的是这里
pub fn known(id: &str) -> bool {
    clients::adoptable().iter().any(|c| c.id == id)
        || clients::manual_only().iter().any(|m| m.id == id)
        || tw_adopt::wsl::split_key_id(id).is_some()
}

pub fn unknown(id: &str) -> Msg {
    msg!("control.client_unknown", client = id => "`{client}` is not a client we know.")
}

/// 客户端页的那一张表。
///
/// `models` 是要把模型写进配置的客户端（opencode、Pi、oh-my-pi、Grok Build、Qwen Code）和要从中
/// 挑一个默认模型的（Hermes Agent）此刻从网关问到的模型清单，按客户端 id：拿它和配置里写着的
/// 比，不一样就提示更新；手动配置的那几项也照它写。问不到的不在里面。
///
/// `backups` 是这一份的备份目录：接管着的客户端按它分出是不是这一份接管的（[`ours`]）。
pub fn list(
    home: &Path,
    backups: &Path,
    gw: &Gateway,
    models: &BTreeMap<String, Vec<ModelCard>>,
) -> wire::ClientsResponse {
    // 「使用中」的依据：**我们改了一个文件，但那个文件有没有被读到，只有请求能证明**
    // —— 而且是带着为它生成的那把密钥的请求。按请求头里自报的客户端标识算的话，
    // 一个没接管的客户端冒用那个标识就能让它显示成「使用中」
    let key_of = |id: &str| gw.key_of(id).map(|k| (k.name.clone(), k.last_seen_ms));
    // 手动配置时要写的字段按一把占位的密钥算：值本来就不回显，只要知道哪一项是密钥
    let placeholder = clients::Gateway {
        base: gw.base.clone(),
        key: Some(String::new()),
        models: Vec::new(),
    };
    let detected = all(home)
        .iter()
        .map(|c| {
            let d = detect::detect_one(c, home);
            let (key, last_seen_ms) = key_of(d.id).unzip();
            let now = models.get(d.id);
            let gw = clients::Gateway {
                models: now.cloned().unwrap_or_default(),
                ..placeholder.clone()
            };
            let manual = setup_of(c, c.manual_steps(), &gw);
            // 这一份接管着、而且两边都读得到才比：没接管的没有清单可比，问不到的
            // 不知道该是什么
            let stale = ours(&d, backups)
                && matches!(
                    (&d.models, now),
                    (Some(written), Some(now))
                        if d.model_config_stale || c.models_stale(written, now)
                );
            let mut v = detected_view(d, backups, key, last_seen_ms.flatten(), manual, |p| {
                p.display().to_string()
            });
            v.models_stale = stale;
            v.movable = tw_adopt::locations::layout(c.id).is_some();
            v
        })
        .collect();
    let manual = clients::manual_only()
        .into_iter()
        .map(|m| {
            let (key, last_seen_ms) = key_of(m.id).unzip();
            wire::ManualClient {
                id: m.id.to_string(),
                name: m.name.to_string(),
                last_seen_ms: last_seen_ms.flatten(),
                key,
                setup: wire::ManualSetup {
                    steps: m.steps(),
                    fields: Vec::new(),
                    endpoint: m.endpoint(&placeholder),
                },
                caveat: m.caveat(),
                movable: tw_adopt::locations::layout(m.id).is_some(),
            }
        })
        .collect();
    wire::ClientsResponse {
        clients: detected,
        manual,
        keys: gw.keys.iter().map(|k| k.name.clone()).collect(),
        gateway_base: gw.base.clone(),
        // 顺序存在 `app.json` 里，由命令那一层填（[`crate::clients::list_clients`]）
        order: Vec::new(),
    }
}

/// 一个检测结果在界面上的样子。`shown` 决定路径怎么写：这台电脑上原样，WSL
/// 里的写成 WSL 终端里的样子
///
/// **`adopted_at_ms` 只给这一份接管的。**另一个 ThinkWatch Lite 接管的（[`theirs`]）标成
/// `other_instance`，界面上不给还原、也不给接管 —— 它的备份在那一份的数据目录里，
/// 从这里动它，那一份的接管记录就对不上了。
fn detected_view(
    d: detect::Detected,
    backups: &Path,
    key: Option<String>,
    last_seen_ms: Option<u64>,
    manual: wire::ManualSetup,
    shown: impl Fn(&Path) -> String,
) -> wire::DetectedClient {
    let (mine, other) = (ours(&d, backups), theirs(&d, backups));
    wire::DetectedClient {
        last_seen_ms,
        key,
        manual,
        id: d.id.to_string(),
        name: d.name.to_string(),
        path: shown(&d.path),
        real: shown(&d.real),
        installed: d.installed,
        has_config: d.has_config,
        adopted_at_ms: d.adopted_at_ms.filter(|_| mine),
        other_instance: other,
        endpoint: d.endpoint,
        shadows: d.shadows.iter().map(|p| shown(p)).collect(),
        takes_effect: d.takes_effect.into(),
        warns_when_silent: d.takes_effect.warns_when_silent(),
        verified: d.verified.into(),
        costs: d.costs,
        models_stale: false,
        config_needs_update: mine && d.config_needs_update,
        models: d.models.map(|ms| ms.into_iter().map(|m| m.id).collect()),
        movable: false,
        managed: d.managed.as_ref().map(|by| {
            plan::PlanError::Managed {
                client: d.name.into(),
                by: by.clone(),
            }
            .msg()
        }),
    }
}

/// 一个 WSL 发行版里的客户端：第一批的那几个（`tw_adopt::wsl::CLIENTS`）。
///
/// 和这台电脑上的一样检测、一样给手动配置的方法，只是 home 是 WSL 里的，密钥是
/// 为 WSL 里这一份单独发的那把（`tw_adopt::wsl::key_id`）。
pub fn list_wsl(
    w: &tw_adopt::wsl::WslHome,
    backups: &Path,
    gw: &Gateway,
) -> Vec<wire::DetectedClient> {
    let placeholder = clients::Gateway {
        base: gw.base.clone(),
        key: Some(String::new()),
        models: Vec::new(),
    };
    all(&w.home)
        .iter()
        .filter(|c| tw_adopt::wsl::CLIENTS.contains(&c.id))
        .map(|c| {
            let d = detect::detect_one(c, &w.home);
            let owner = tw_adopt::wsl::key_id(c.id, w.name());
            let k = gw.key_of(&owner);
            let manual = setup_of(c, c.manual_steps_wsl(w), &placeholder);
            detected_view(
                d,
                backups,
                k.map(|k| k.name.clone()),
                k.and_then(|k| k.last_seen_ms),
                manual,
                |p| w.shown(p),
            )
        })
        .collect()
}

/// 手动配置一个能接管的客户端：打开哪个文件、写哪几项、填哪个地址。
/// 写的那几项就是接管时写的那几项 —— 两条路写出来的配置一模一样。
fn setup_of(c: &Client, steps: Vec<Msg>, gw: &clients::Gateway) -> wire::ManualSetup {
    wire::ManualSetup {
        steps,
        // 另一份文件里的那几项接在后面，步骤里说了它们在哪个文件
        fields: clients::edits(c, gw)
            .iter()
            .chain(&clients::also_edits(c, gw))
            .map(|e| {
                if c.format == clients::Format::Toml && e.value == tw_adopt::json::Val::Null {
                    field(wire::FieldOp::Remove, &e.path, None, e.secret)
                } else {
                    field(wire::FieldOp::Set, &e.path, Some(&e.value), e.secret)
                }
            })
            .collect(),
        endpoint: c.endpoint(gw),
    }
}

/// 一处字段改动在界面上的样子。**密钥不回显**，哪怕是打码的。
fn field(
    op: wire::FieldOp,
    path: &[String],
    value: Option<&tw_adopt::json::Val>,
    secret: bool,
) -> wire::FieldChange {
    wire::FieldChange {
        op,
        path: path.join("."),
        value: if secret {
            None
        } else {
            value.map(|v| v.to_line())
        },
        secret,
    }
}

/// 接管这个客户端时哪几项是密钥。按一把占位的密钥算 —— 只看路径。
/// 主配置和另一份文件的路径不会撞（一个以行 id 开头，一个以 `refs` 开头）。
///
/// `models` 是这次写进去的模型：Grok Build 一个模型一张表，整张表算密钥，路径跟着模型走
fn secret_paths(c: &Client, models: &[ModelCard]) -> Vec<Vec<String>> {
    let gw = clients::Gateway {
        base: String::new(),
        key: Some(String::new()),
        models: models.to_vec(),
    };
    // opencode 的两种写法（`provider` 和 v2 原生的 `providers`）的密钥路径都算进来
    let native = clients::edits_for(c, &gw, r#"{"providers": {"thinkwatch": {}}}"#);
    let mut out: Vec<Vec<String>> = clients::edits(c, &gw)
        .into_iter()
        .chain(clients::also_edits(c, &gw))
        .chain(native)
        .chain(clients::edits_for(c, &gw, ""))
        .filter(|e| e.secret)
        .map(|e| e.path)
        .collect();
    out.dedup();
    out
}

fn secret_roots(c: &Client) -> &'static [&'static str] {
    clients::also(c).map_or(&[], |a| a.secret_roots)
}

fn fields_of(p: &plan::Plan, secrets: &[Vec<String>]) -> Vec<wire::FieldChange> {
    p.targets
        .iter()
        .map(|t| match t {
            plan::Target::Set(path, v) => {
                field(wire::FieldOp::Set, path, Some(v), secrets.contains(path))
            }
            plan::Target::Remove(path) => {
                field(wire::FieldOp::Remove, path, None, secrets.contains(path))
            }
        })
        .collect()
}

/// 密钥在界面上的样子。
///
/// **界面上永远不显示真正的密钥**，diff 里也不行 —— 用户会截图这一屏
/// 来问「这样对吗」。落盘写的仍然是真值，[`wire::PlanView`] 上那两个
/// 字段的文档里写清了这一点。
const MASK: &str = "«the gateway key from config.yaml»";

/// 别的密钥在界面上的样子：用户自己的（接管时被换下来的、还原时要放回去的），
/// 和 MCP server 的环境变量、请求头
const HIDDEN: &str = "«hidden secret»";

/// 不带引号地出现在别处（哨兵注释里）时，比这还短的值不去盖：盖一个 `1` 会把整份
/// diff 里的每一个 `1` 都换掉
const SHORTEST_SECRET: usize = 8;

/// 一份改动在界面上要盖住的值。
///
/// **diff 画的是整份文件**，里面除了我们写进去的网关那把，还有用户自己的密钥
/// —— 只盖网关那把的话，其余的全都原样出现在这一屏上。
pub(crate) struct Hide {
    /// 网关的那几把，出现在哪儿都换成 [`MASK`]
    gateway: Vec<String>,
    /// 密钥字段上的值（用户自己的，也可能是网关那把），换成 [`HIDDEN`]：带引号的
    /// 整串一律换；不带引号的 —— 哨兵注释里抄着的那一份（`# was …: sk-…`）、YAML
    /// 里的裸值 —— 够长的才换
    fields: Vec<String>,
    /// **只换整个带引号的字符串**：MCP server 的环境变量和请求头。里面也会有
    /// `production` 这种平常的词，写在别处的那些不该跟着被盖住
    quoted: Vec<String>,
}

impl Hide {
    pub(crate) fn new(
        gateway: impl IntoIterator<Item = String>,
        fields: impl IntoIterator<Item = String>,
        quoted: impl IntoIterator<Item = String>,
    ) -> Hide {
        // 长的先换：一个值是另一个的一段时，先换短的会把长的拆成两截，剩下那截就漏了
        fn tidy(v: impl IntoIterator<Item = String>, shortest: usize) -> Vec<String> {
            let mut v: Vec<String> = v
                .into_iter()
                .filter(|s| s.chars().count() >= shortest)
                .collect();
            v.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
            v.dedup();
            v
        }
        Hide {
            // 空的会在每个字符之间插一遍，那不是脱敏是毁掉整份 diff
            gateway: tidy(gateway, 1),
            fields: tidy(fields, 1),
            quoted: tidy(quoted, SHORTEST_SECRET),
        }
    }

    /// 这份改动（连同另外那几份文件）要盖住的：网关的那几把、`secrets` 这几条路径上
    /// 的值、MCP server 的环境变量和请求头、Claude Code `env` 里装着凭据的变量
    fn of(p: &plan::Plan, secrets: &[Vec<String>], gateway: &[&str]) -> Hide {
        let texts = || {
            std::iter::once(p)
                .chain(&p.also)
                .flat_map(|x| x.before.iter().chain([&x.after]).map(move |t| (x, t)))
        };
        let quoted: Vec<String> = texts()
            .flat_map(|(x, t)| tw_adopt::mcp::server_secrets(x.format, t))
            .collect();
        // 用户自己的凭据：Claude Code `env` 里 `/setup-bedrock` 写下的、Grok Build 别的模型表
        // 里的 `api_key`、Qwen Code `/auth` 写在 `env` 里的…（`clients::credential_values`）。
        // 和密钥字段上的值一样，带引号的、不带引号的都换 —— YAML 里它们常常不带引号。太短的
        // 不算：盖一个 `none` 会把整份 diff 里的每一个 `"none"` 都换掉
        let creds = texts()
            .flat_map(|(x, t)| clients::credential_values(&x.client, t))
            .filter(|v| v.chars().count() >= SHORTEST_SECRET);
        Hide::new(
            gateway.iter().map(|k| k.to_string()),
            p.values_at(secrets).into_iter().chain(creds),
            quoted,
        )
    }

    pub(crate) fn apply(&self, text: &str) -> String {
        let mut out = text.to_string();
        for k in &self.gateway {
            out = out.replace(k.as_str(), MASK);
        }
        for v in &self.fields {
            out = hide_quoted(&out, v);
            if v.chars().count() >= SHORTEST_SECRET {
                out = out.replace(v.as_str(), HIDDEN);
            }
        }
        for v in &self.quoted {
            out = hide_quoted(&out, v);
        }
        out
    }
}

/// 把 `v` 作为一整个带引号的字符串出现的地方换成 [`HIDDEN`]：JSON、TOML、YAML 的双引号
/// 字符串（引号、反斜杠的转义几家一样），和单引号的那种
fn hide_quoted(text: &str, v: &str) -> String {
    let mut out = text.to_string();
    if let Ok(q) = serde_json::to_string(v) {
        out = out.replace(&q, &format!("\"{HIDDEN}\""));
    }
    out.replace(&format!("'{v}'"), &format!("'{HIDDEN}'"))
}

/// 改之前那几份原文的指纹：确认框里给人看的改动是按它们算的。
///
/// **落盘时按那一刻的文件重算一遍计划**（密钥这一刻才发、模型清单这一刻才问），所以
/// 文件要是在人看改动的这段时间里被改过 —— 客户端自己改了一项设置、用户手改了一行 ——
/// 写下去的就不是确认过的那一份，而写入那一步自己的核对（`adopt.file.changed`）只管
/// 重算和写入之间，管不到这一段。确认时界面把它原样带回来，重算出来的对不上就什么都
/// 不写（[`still_as_reviewed`]）。
///
/// 种子是**这个进程里随机的**：交给界面的是一个只在本进程里有意义的数。原文里有密钥，
/// 指纹不该能拿去和猜测的内容对照。
pub fn fingerprint<'a>(files: impl IntoIterator<Item = (&'a Path, Option<&'a [u8]>)>) -> String {
    fingerprint_with(files, std::iter::empty())
}

/// [`fingerprint`]，再加上几个字段名
fn fingerprint_with<'a>(
    files: impl IntoIterator<Item = (&'a Path, Option<&'a [u8]>)>,
    fields: impl IntoIterator<Item = &'a [String]>,
) -> String {
    use std::hash::{BuildHasher, Hash, Hasher};
    static SEED: std::sync::OnceLock<std::hash::RandomState> = std::sync::OnceLock::new();
    let mut h = SEED.get_or_init(std::hash::RandomState::new).build_hasher();
    for (path, before) in files {
        path.hash(&mut h);
        before.hash(&mut h);
    }
    for f in fields {
        f.hash(&mut h);
    }
    format!("{:016x}", h.finish())
}

/// 一份接管、还原计划读到的那几份原文：它自己的文件，加上同一次改动里的另外几份。
///
/// **再加上关掉的云服务商开关**（`tw_adopt::cloud`）：关哪几个除了看这几份文件，还看
/// shell 配置和用户环境。两次之间那边变了，写下去的就会多一项或少一项确认框里没有的
/// 改动 —— 这样的也当「改过了」，重新给人看
pub fn plan_fingerprint(p: &plan::Plan) -> String {
    let switches = p.targets.iter().filter_map(|t| match t {
        plan::Target::Set(path, _)
            if path.len() == 2
                && path[0] == "env"
                && tw_adopt::cloud::SWITCHES.iter().any(|(n, _)| path[1] == *n) =>
        {
            Some(path.as_slice())
        }
        _ => None,
    });
    fingerprint_with(
        std::iter::once(p)
            .chain(&p.also)
            .map(|x| (x.path.as_path(), x.before.as_deref().map(str::as_bytes))),
        switches,
    )
}

/// 落盘之前核对：重算出来的计划读到的原文，还是确认框里那一份（[`fingerprint`]）。
///
/// 界面没带（`None`）就不核对 —— 全部还原、卸载时的还原走的是没有差异可看的那条路。
pub fn still_as_reviewed(expect: Option<&str>, now: &str, client: &str) -> Result<(), Msg> {
    match expect {
        Some(e) if e != now => Err(msg!(
            "adopt.plan.stale", client = client =>
            "{client}'s configuration changed while the change was being reviewed, so \
             nothing was written. Look at the change again"
        )),
        _ => Ok(()),
    }
}

fn view(
    p: &plan::Plan,
    secrets: &[Vec<String>],
    roots: &[&str],
    gateway: &[&str],
) -> wire::PlanView {
    let hide = Hide::of(p, secrets, gateway);
    // 另一份文件里整段是密钥的那几节（dsh 凭据文件的 `refs`、`records`）整段打码
    let file = |t: &str| hide.apply(&tw_adopt::yaml::mask_under(t, roots, MASK));
    let main = |t: &str| {
        if p.client == "minimax-code" {
            hide.apply(&tw_adopt::yaml::mask_values(
                t,
                &[],
                &[
                    "apiKey",
                    "apiKeys",
                    "headers",
                    "token",
                    "api_key",
                    "accessToken",
                    "refreshToken",
                    "access_token",
                    "refresh_token",
                    "clientSecret",
                    "client_secret",
                    "oauth",
                    "env",
                ],
                MASK,
            ))
        } else {
            hide.apply(t)
        }
    };
    wire::PlanView {
        client: p.client.clone(),
        path: p.path.display().to_string(),
        before: p.before.as_deref().map(main),
        after: main(&p.after),
        notes: p.notes.clone(),
        shadows: p.shadows.iter().map(|x| x.display().to_string()).collect(),
        noop: p.is_noop(),
        carries_secret: p.carries_secret || p.also.iter().any(|a| a.carries_secret),
        fields: fields_of(p, secrets),
        key: None,
        key_created: false,
        digest: plan_fingerprint(p),
        also: p
            .also
            .iter()
            .map(|a| wire::FilePlanView {
                path: a.path.display().to_string(),
                before: a.before.as_deref().map(file),
                after: file(&a.after),
                fields: fields_of(a, secrets),
                noop: a.is_noop(),
                deletes: a.delete_file,
            })
            .collect(),
        bedrock: p.bedrock.clone().map(Into::into),
        desktop_rule: None,
    }
}

/// 没被占用的密钥名。客户端 id 本身被占了就往后编号 —— 和 core 发密钥时
/// 起的名字是同一个规则，接管确认框里说的名字才对得上落盘时建的那把
fn free_name(keys: &[ClientView], id: &str) -> String {
    let taken = |n: &str| keys.iter().any(|k| k.name == n);
    if !taken(id) {
        return id.to_string();
    }
    (2..)
        .map(|n| format!("{id}-{n}"))
        .find(|n| !taken(n))
        .unwrap_or_else(|| id.to_string())
}

/// 算一份接管改动。**不写任何东西。**
///
/// **算一份改动不该写任何东西**，所以这里不建密钥：没有为它留着的，就按默认那把
/// 算 —— diff 里的密钥本来就是打码的。落盘时写进去的是哪一把要**在确认之前说**：
/// 新建一把和沿用一把，对用户是两件事。
///
/// `models` 是这把密钥在网关上能用的模型（只有要把模型写进配置的客户端用得上，
/// 见 [`Client::writes_models`]）。
pub fn plan_adopt(
    home: &Path,
    id: &str,
    gw: &Gateway,
    models: Vec<ModelCard>,
    around: &Around,
) -> Result<wire::PlanView, Msg> {
    plan_adopt_as(home, id, id, gw, models, around)
}

/// [`plan_adopt`]，密钥归在 `owner` 名下。WSL 里的那一份用它自己的一把
/// （`tw_adopt::wsl::key_id`），不和这台电脑上的同一个客户端共用
pub fn plan_adopt_as(
    home: &Path,
    id: &str,
    owner: &str,
    gw: &Gateway,
    models: Vec<ModelCard>,
    around: &Around,
) -> Result<wire::PlanView, Msg> {
    plan_adopt_picking(home, id, owner, gw, models, around).map(|(v, _)| v)
}

/// [`plan_adopt_as`]，连同「要不要给 Claude Desktop 选模型」
/// （`tw_adopt::desktop::model_pick`）：要选的话，网关上那条规则由调用方去问 core 再算
/// （[`super::desktop_rule`]）
pub fn plan_adopt_picking(
    home: &Path,
    id: &str,
    owner: &str,
    gw: &Gateway,
    models: Vec<ModelCard>,
    around: &Around,
) -> Result<(wire::PlanView, Option<tw_adopt::desktop::ModelPick>), Msg> {
    let c = find(id, home)?;
    let (name, value, created) = key_for(gw, owner)?;
    let target = clients::Gateway {
        base: gw.base.clone(),
        key: Some(value),
        models,
    };
    let p = plan_for(&c, home, &target, around).map_err(|e| e.msg())?;
    let mut v = view(
        &p,
        &secret_paths(&c, &target.models),
        secret_roots(&c),
        target.key.as_deref().as_slice(),
    );
    v.key = Some(name);
    v.key_created = created;
    Ok((v, p.pick_model))
}

/// 接管时写进去的是哪一把：`owner` 名下留着的，没有就按默认那把算（落盘时才
/// 新建）。给出名字、值、是不是要新建
pub fn key_for(gw: &Gateway, owner: &str) -> Result<(String, String, bool), Msg> {
    Ok(match gw.key_of(owner) {
        Some(k) => (k.name.clone(), k.key.clone(), false),
        None => {
            let default = gw.keys.iter().find(|k| k.default).ok_or_else(no_keys)?;
            (free_name(&gw.keys, owner), default.key.clone(), true)
        }
    })
}

/// Claude Desktop 一次改四个文件，交给 `tw_adopt::desktop`；模型清单从 `gw.models`
/// 里挑它认的那些
fn plan_for(
    c: &Client,
    home: &Path,
    gw: &clients::Gateway,
    around: &Around,
) -> Result<plan::Plan, plan::PlanError> {
    if c.id == tw_adopt::desktop::ID {
        let ids: Vec<String> = gw.models.iter().map(|m| m.id.clone()).collect();
        tw_adopt::desktop::plan_adopt(c, home, gw, Some(&ids), around)
    } else {
        plan::plan_adopt(c, home, gw, around)
    }
}

/// 一把网关密钥都还没有：先建一把，才谈得上把客户端指向网关。和 core 发密钥时
/// 说的是同一句
fn no_keys() -> Msg {
    msg!(
        "control.no_keys" =>
        "config.yaml has no gateway key yet. Create one before pointing a client at the \
         gateway."
    )
}

/// 落盘。**用户在 diff 上点过确认之后才该到这里。**
///
/// `target` 里的密钥是 core 此刻为它发的那把（为它留着的，或者这一刻新建的）：**先有
/// 钥匙再写对方的配置** —— 反过来的话，中间那一刻对方配置里写着一把网关不认识的钥匙。
///
/// `expect` 是确认框里那份改动的 [`fingerprint`]：这中间文件被改过就什么都不写。
pub fn adopt(
    home: &Path,
    backups: &Path,
    id: &str,
    target: &clients::Gateway,
    expect: Option<&str>,
    around: &Around,
) -> Result<wire::AdoptResponse, Msg> {
    prepare_adopt(home, backups, id, target, expect, around)?.write(backups)
}

/// 核对过、还没落盘的一份接管改动（[`prepare_adopt`]）。
///
/// 接管 Claude Desktop 时，网关上那条规则要**夹在核对和落盘之间**写：先有规则再写它的
/// 配置（和「先有钥匙」同一个道理），而核对没过时一条规则都不该留下
pub struct Prepared {
    c: Client,
    plan: plan::Plan,
}

impl Prepared {
    /// 要给 Claude Desktop 选模型时，写进它配置的名称和网关列出的候选
    pub fn pick_model(&self) -> Option<&tw_adopt::desktop::ModelPick> {
        self.plan.pick_model.as_ref()
    }

    /// 落盘
    pub fn write(self, backups: &Path) -> Result<wire::AdoptResponse, Msg> {
        let a = plan::apply(&self.c, &self.plan, backups).map_err(|e| e.msg())?;
        Ok(wire::AdoptResponse {
            real: a.real.display().to_string(),
            backup: a.backup.display().to_string(),
            created: a.created,
            warnings: a.warnings,
            // **在接管完成那一屏说，不是等五分钟后再说**
            takes_effect: self.c.takes_effect.into(),
        })
    }
}

/// [`adopt`] 的前一半：按此刻的文件重算、和确认框里那一份核对。**不写任何东西**
pub fn prepare_adopt(
    home: &Path,
    backups: &Path,
    id: &str,
    target: &clients::Gateway,
    expect: Option<&str>,
    around: &Around,
) -> Result<Prepared, Msg> {
    // 什么时候生效按装着的版本说（opencode v2 不用重启）
    let c = find(id, home)?.here(home);
    not_theirs(&c, home, backups)?;
    let plan = plan_for(&c, home, target, around).map_err(|e| e.msg())?;
    still_as_reviewed(expect, &plan_fingerprint(&plan), c.name)?;
    Ok(Prepared { c, plan })
}

/// 算一份还原改动。**不写任何东西。**
pub fn plan_restore(home: &Path, id: &str, keys: &[ClientView]) -> Result<wire::PlanView, Msg> {
    plan_restore_as(home, id, id, keys)
}

/// [`plan_restore`]，留下的那把密钥归在 `owner` 名下
pub fn plan_restore_as(
    home: &Path,
    id: &str,
    owner: &str,
    keys: &[ClientView],
) -> Result<wire::PlanView, Msg> {
    let c = find(id, home)?;
    let p = plan::plan_restore(&c, home).map_err(|e| e.msg())?;
    // 还原的 diff 里，**要打码的还有用户自己的原始密钥** —— 它正要被写
    // 回去，而它比我们那把更不该出现在截图里。`view` 按密钥字段上的值盖住它；
    // 网关那几把也是按字段盖的，core 不在、连着远程（这里拿到的密钥清单是空的、
    // 或者是别的机器上的）时照样盖得住
    let gateway: Vec<&str> = keys.iter().map(|k| k.key.as_str()).collect();
    let mut v = view(&p, &secret_paths(&c, &[]), secret_roots(&c), &gateway);
    // 还原不删密钥：说清留下的是哪一把，下次接管直接用它
    v.key = keys
        .iter()
        .find(|k| k.client.as_deref() == Some(owner))
        .map(|k| k.name.clone());
    Ok(v)
}

/// 还原。
///
/// **走的是「把我们写的那几个字段改回去」，不是「拿全文备份覆盖」**
/// —— 后者会把用户这三个月里加的 MCP server、调的权限、写的 hook 全部
/// 抹掉。不问 core：还原用不着密钥，core 不在的时候也要能退回去。
///
/// `expect` 和 [`adopt`] 的一样：确认框里那份改动的指纹，不带就不核对。
pub fn restore(
    home: &Path,
    backups: &Path,
    id: &str,
    expect: Option<&str>,
) -> Result<wire::AdoptResponse, Msg> {
    let c = find(id, home)?.here(home);
    not_theirs(&c, home, backups)?;
    let p = plan::plan_restore(&c, home).map_err(|e| e.msg())?;
    still_as_reviewed(expect, &plan_fingerprint(&p), c.name)?;
    let a = plan::apply_restore(&c, &p, backups).map_err(|e| e.msg())?;
    Ok(wire::AdoptResponse {
        real: a.real.display().to_string(),
        backup: a.backup.display().to_string(),
        created: false,
        warnings: p.notes,
        takes_effect: c.takes_effect.into(),
    })
}

/// 「我明明配了，为什么没生效」—— 走一遍优先级链。
pub fn diagnose(home: &Path, id: &str, around: &Around) -> Result<Vec<wire::FindingView>, Msg> {
    let c = find(id, home)?;
    Ok(findings(detect::diagnose(&c, home, None, around)))
}

/// WSL 里的那一份走一遍同样的链
pub fn diagnose_wsl(w: &tw_adopt::wsl::WslHome, id: &str) -> Result<Vec<wire::FindingView>, Msg> {
    let c = find(id, &w.home)?;
    Ok(findings(detect::diagnose_wsl(&c, w)))
}

fn findings(f: Vec<detect::Finding>) -> Vec<wire::FindingView> {
    f.into_iter()
        .map(|f| wire::FindingView {
            level: match f.level {
                detect::Level::Blocking => wire::FindingLevel::Blocking,
                detect::Level::Suspect => wire::FindingLevel::Suspect,
                detect::Level::Clear => wire::FindingLevel::Clear,
            },
            title: f.title,
            detail: f.detail,
            fix: f.fix,
        })
        .collect()
}

/// 这一份接管着它：接管着，而且接管时那份全文备份在这一份的备份目录 `backups` 里
/// （[`tw_adopt::foreign::is_ours`]）。
pub fn ours(d: &detect::Detected, backups: &Path) -> bool {
    d.adopted_at_ms.is_some()
        && d.backup
            .as_deref()
            .is_none_or(|b| tw_adopt::foreign::is_ours(backups, b))
}

/// 接管着它的是另一个 ThinkWatch Lite（安装版和绿色版各有一份数据目录）。**这一份
/// 不还原它、也不改它**：备份在那一份那里，接管记录也归那一份管
pub fn theirs(d: &detect::Detected, backups: &Path) -> bool {
    d.adopted_at_ms.is_some() && !ours(d, backups)
}

/// 另一个 ThinkWatch Lite 接管着它时，动它之前说的那一句
pub fn other_instance(client: &str) -> Msg {
    msg!(
        "adopt.other_instance", client = client =>
        "{client} is connected by another ThinkWatch Lite. Restore it from the ThinkWatch Lite \
         that connected it."
    )
}

/// 动之前先看一眼：另一个 ThinkWatch Lite 接管着的不动
fn not_theirs(c: &Client, home: &Path, backups: &Path) -> Result<(), Msg> {
    if theirs(&detect::detect_one(c, home), backups) {
        return Err(other_instance(c.name));
    }
    Ok(())
}

/// 此刻**这一份**接管着的客户端。
pub fn adopted(home: &Path, backups: &Path) -> Vec<Client> {
    all(home)
        .into_iter()
        .filter(|c| ours(&detect::detect_one(c, home), backups))
        .collect()
}

/// 此刻由另一个 ThinkWatch Lite 接管着的客户端（[`theirs`]）。「全部还原」跳过它们，
/// 结果里列出来
pub fn adopted_elsewhere(home: &Path, backups: &Path) -> Vec<Client> {
    all(home)
        .into_iter()
        .filter(|c| theirs(&detect::detect_one(c, home), backups))
        .collect()
}

/// 此刻接管着、**配置里指着这台机器上的网关**的客户端，连同它此刻的端点。
///
/// 连着远程 core 时，它们的请求落到一个已经停了的网关上：客户端页把它们单独标出来，
/// 切换确认里说有几个，「改为指向服务器」改的也正是这几个。指着别处的（已经改过去
/// 了、或者用户自己指到了别的机器）不在里面。
pub fn adopted_on_this_machine(home: &Path, backups: &Path) -> Vec<(Client, String)> {
    pointing_here(home, backups, all(home))
}

/// [`adopted_on_this_machine`]，WSL 里的那一份：只看第一批的那几个
/// （`tw_adopt::wsl::CLIENTS`）。本机时 WSL 里的客户端写的也是 `127.0.0.1`，
/// 指的是 Windows 上的网关
pub fn adopted_on_this_machine_wsl(
    w: &tw_adopt::wsl::WslHome,
    backups: &Path,
) -> Vec<(Client, String)> {
    all(&w.home)
        .into_iter()
        .filter(|c| tw_adopt::wsl::CLIENTS.contains(&c.id))
        .filter_map(|c| {
            let d = detect::detect_one(&c, &w.home);
            if !ours(&d, backups) {
                return None;
            }
            let endpoint = d.endpoint?;
            let owner = tw_adopt::wsl::key_id(c.id, w.name());
            (is_loopback(&endpoint)
                || super::network::is_managed_endpoint(backups, &owner, &endpoint))
            .then_some((c, endpoint))
        })
        .collect()
}

/// 另一个 ThinkWatch Lite 接管的不算：改为指向服务器也不该改它们
fn pointing_here(
    home: &Path,
    backups: &Path,
    cs: impl IntoIterator<Item = Client>,
) -> Vec<(Client, String)> {
    cs.into_iter()
        .filter_map(|c| {
            let d = detect::detect_one(&c, home);
            if !ours(&d, backups) {
                return None;
            }
            let endpoint = d.endpoint?;
            is_loopback(&endpoint).then_some((c, endpoint))
        })
        .collect()
}

/// 一个端点指的是不是这台机器：`127.0.0.1`、`localhost`、`[::1]`
pub fn is_loopback(endpoint: &str) -> bool {
    host_port(endpoint).is_some_and(|hp| {
        let host = match hp.rsplit_once(':') {
            // `[::1]:8788` 这种，方括号里才是主机
            Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => h,
            _ => hp,
        };
        let host = host.trim_start_matches('[').trim_end_matches(']');
        host == "localhost"
            || host == "::1"
            || host
                .parse::<std::net::Ipv4Addr>()
                .is_ok_and(|a| a.is_loopback())
    })
}

/// `http://127.0.0.1:8788/v1` → `127.0.0.1:8788`
pub fn host_port(endpoint: &str) -> Option<&str> {
    let rest = endpoint.split_once("://").map_or(endpoint, |(_, r)| r);
    let hp = rest.split(['/', '?', '#']).next()?;
    (!hp.is_empty()).then_some(hp)
}

/// 这把密钥是为某个客户端生成的，而那个客户端此刻正被接管着吗。返回那个客户端。
///
/// 接管状态在对方配置旁边的记录里，读它要走文件系统 —— 所以这件事只有这台机器
/// 答得上来，core 答不上。
///
/// 只算**这一份**接管着的：另一个 ThinkWatch Lite 接管的，配置里写的是那一份的密钥，
/// 删、换这一份的密钥都碍不着它
pub fn adopted_owner(
    home: &Path,
    backups: &Path,
    keys: &[ClientView],
    key: &str,
) -> Option<Client> {
    let id = keys.iter().find(|k| k.name == key)?.client.as_deref()?;
    let c = find(id, home).ok()?;
    ours(&detect::detect_one(&c, home), backups).then_some(c)
}

/// 接管着的这个客户端里还写着这把密钥：先还原它，才能删这把密钥。和 core 以前
/// 说的是同一句
pub fn key_used_by(client: &str) -> Msg {
    msg!(
        "control.key_used_by_client", client = client =>
        "{client} is pointed at the gateway and has this key in its configuration. \
         Restore it before deleting the key."
    )
}

/// 把一个接管着的客户端重新指一次：换一个网关地址、或者换一把密钥。
///
/// 更换密钥之后的同步走这里；从本机切到远程 core 时「把已接管的客户端一起改为指向
/// 服务器」也是这一步，只是地址和密钥换成了那边的。走的是接管那一套：算出改动、写之前
/// 全文备份，接管记录里的原值不变，还原照样回到接管之前。
pub fn repoint(
    home: &Path,
    backups: &Path,
    c: &Client,
    base: &str,
    key: &str,
    models: Vec<ModelCard>,
    around: &Around,
) -> Result<wire::KeySynced, wire::KeySyncFailed> {
    let c = &c.clone().here(home);
    if let Err(error) = not_theirs(c, home, backups) {
        return Err(wire::KeySyncFailed {
            client: c.id.to_string(),
            name: c.name.to_string(),
            error,
        });
    }
    let target = clients::Gateway {
        base: base.to_string(),
        key: Some(key.to_string()),
        models,
    };
    // **和接管走同一个入口**（[`plan_for`]）：Claude Desktop 一次改四个文件、模型清单
    // 从 `models` 里挑，按单个文件的通用那一套算的话，它的模型列表和另外几份都不跟着换
    plan_for(c, home, &target, around)
        .and_then(|p| plan::apply(c, &p, backups))
        .map(|a| wire::KeySynced {
            client: c.id.to_string(),
            name: c.name.to_string(),
            takes_effect: c.takes_effect.into(),
            backup: a.backup.display().to_string(),
        })
        .map_err(|e| wire::KeySyncFailed {
            client: c.id.to_string(),
            name: c.name.to_string(),
            error: e.msg(),
        })
}

/// 测试用的假机器，`super::tests`（改为指向服务器那几条）也用
#[cfg(test)]
pub(crate) mod tests;
