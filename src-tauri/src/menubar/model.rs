//! 菜单栏那一块和它的菜单要显示什么。
//!
//! **只有数据和文案，没有 AppKit。**macOS 把它画成原生菜单，别的平台画成托盘
//! 菜单；什么时候出现哪一节、数字怎么写、哪一行变色，都在这里定、在这里测。
//! 画的那一层只管照着画。

/// 菜单栏上显示什么。设置里的四档，出厂是标识和数值
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    #[default]
    Full,
    Icon,
    Numbers,
    /// 不显示：菜单栏上没有这一项。窗口关着时再打开一次应用，主窗口就回来了
    /// （`RunEvent::Reopen`，见 `lib.rs`）
    Hidden,
}

/// 网关此刻的状态。守护进程的几种状态按「用户该知道什么」归成这几类
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Gateway {
    /// 正在起来，或者崩了之后正在重启
    #[default]
    Starting,
    Running,
    /// 连续启动失败，只剩控制面：配置和历史能看，转发停了
    SafeMode,
    /// 程序本身跑不了：找不到、不能执行
    Failed,
    /// 停下了，没有在重启
    Stopped,
    /// 连着远程 core，眼下连不上（正在重连）
    Unlinked,
}

impl Gateway {
    fn running(&self) -> bool {
        matches!(self, Gateway::Running)
    }
}

/// 收一次数得到的全部事实。**都是已经发生的事**，怎么说由 [`build`] 决定
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Snapshot {
    pub gateway: Gateway,
    /// 客户端该连的网关地址（主机:端口，`127.0.0.1:18790`），和「复制网关地址」复制的是同一个。
    /// 网关没在监听、问不到时是 None
    pub addr: Option<String>,
    /// 监听设置没换成的原因，已经是给人看的一句话。旧地址还在服务
    pub listen_error: Option<String>,
    /// 今天的用量。**没问到是 None，不是 0** —— 0 是一个值
    pub today: Option<Today>,
    /// 今天每个本地小时的 token，「今日」那一块右边的小柱子照它画。和 `today` 出自同一问，
    /// 同样是没问到就 None
    pub hourly: Option<Hourly>,
    /// 报过额度的上游
    pub quotas: Vec<Quota>,
    /// 进行中的请求，开始得早的在前
    pub live: Vec<Live>,
    /// 升级之后还在排空的旧 core 手上的请求数（`/status` 的 `draining`）。**算进进行中的个数**，
    /// 不单独提示；它们不在 `live` 里（旧 core 的请求没有实时行）
    pub draining: usize,
    /// 此刻每秒生成多少 token：在跑的请求各自的速度加起来（core 的 `/live`）。**没有在跑的
    /// 请求是 None**；有请求在跑、却都还没开始生成（在等第一个 token，或者是非流式的）是 0
    pub rate: Option<u32>,
    /// 未读的提醒，要紧的在前
    pub notices: Vec<NoticeLine>,
    /// 提醒没有关掉
    pub notices_on: bool,
    /// 手动选择的策略组
    pub groups: Vec<Group>,
    /// 查到了、还没装的新版本
    pub update: Option<String>,
    /// 注册着的呼出快捷键：写在「打开主界面」右边
    pub hotkey: Option<crate::hotkey::Combo>,
    /// 连接列表，本机在最前。「连接」子菜单照它列
    pub connections: Vec<Connection>,
    /// 连着远程时是那台服务器的名字。跟在状态后面写：菜单里的数字、提醒都是那台的
    pub remote: Option<String>,
    pub now_ms: u64,
}

impl Snapshot {
    /// 进行中的个数：这个 core 手上的，加上升级之后还在排空的旧 core 手上的
    pub fn in_progress(&self) -> usize {
        self.live.len() + self.draining
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Connection {
    pub id: String,
    pub name: String,
    pub current: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Today {
    pub requests: i64,
    pub failed: i64,
    /// 输入、输出、缓存读写合计，和概览同一个口径
    pub tokens: i64,
    /// 实测加估算，微分
    pub cost_micros: i64,
    /// 其中估算的那部分，微分
    pub estimated_micros: i64,
    /// 有用量、模型却不在价目表里的请求。**它们的费用不在 `cost_micros` 里**
    pub unpriced: i64,
    /// 没有拿到用量的请求：费用同样算不出来，也不在 `cost_micros` 里
    pub no_usage: i64,
}

impl Today {
    /// 费用写出来的样子，和界面上同一套记号：有算不出钱的请求时，金额只是下限
    /// （「≥」）；**估算不能冒充实测**，含估算的带「~」
    fn cost(&self, amount: fn(i64) -> String) -> String {
        let lower_bound = if self.unpriced + self.no_usage > 0 {
            "≥"
        } else {
            ""
        };
        let estimated = if self.estimated_micros > 0 { "~" } else { "" };
        format!("{lower_bound}{estimated}{}", amount(self.cost_micros))
    }

    /// 费用那一格旁边的小字：金额里缺着的请求，先说能补上的（配个价格）。含估算的
    /// 不在这里说，金额前面那个「~」就是界面上各处说估算的记号
    fn cost_note(&self) -> Option<String> {
        if self.unpriced > 0 {
            Some(tr!(
                format!("{} 条无法计价", self.unpriced),
                format!("{} unpriced", self.unpriced),
                format!("料金不明 {} 件", self.unpriced);
                format!("{} 條無法計價", self.unpriced),
                format!("{} unpriced", self.unpriced),
                format!("{} sin precio", self.unpriced),
            ))
        } else if self.no_usage > 0 {
            Some(tr!(
                format!("{} 条无用量", self.no_usage),
                format!("{} with no usage", self.no_usage),
                format!("使用量なし {} 件", self.no_usage);
                format!("{} 條無用量", self.no_usage),
                format!("{} with no usage", self.no_usage),
                format!("{} sin uso", self.no_usage),
            ))
        } else {
            None
        }
    }
}

/// 一小时，毫秒
pub const HOUR_MS: i64 = 3_600_000;

/// 今天按本地小时分的 token：第 k 格是 `[零点 + k 小时, 零点 + k + 1 小时)`，和 core 分格的
/// 算法一样（从起点数，一格一个桶宽）
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Hourly {
    /// 今天的本地零点，Unix 毫秒
    pub from_ms: i64,
    /// 每一格的 token，铺满今天：一般 24 格，夏令时切换的那天 23 或 25 格。还没到的那几格是 0
    pub tokens: Vec<i64>,
}

/// 小柱子按多少 token 算满格，**至少这么多**：按当天最高的那一小时算满格的话，一天里只有
/// 一个零星的请求时，那一小时就是满满一格，看着像用得很凶。两万差不多是一轮带着上下文的
/// 编程助手对话
pub const SPARK_MIN_PEAK: i64 = 20_000;

/// 小柱子里的一根
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spark {
    /// 这一小时没有用量，或者还没到：画一截淡淡的短线，不画成一根柱子
    Empty,
    /// 过去的一小时。高度是满格的几分之几（`0..=1`）
    Past(f64),
    /// 此刻所在的这一小时，颜色最重
    Now(f64),
}

/// 今天每小时的 token 画成几根小柱子。
///
/// **满格是当天最高的那一小时，但不低于 [`SPARK_MIN_PEAK`]。**哪一格是「此刻」按 `now_ms`
/// 现算：菜单开着时每秒重画一次，过了整点就挪到下一格，不用等下一次收数。时钟走在 core
/// 后面时（连着远程，那边快几分钟），「将来」的格子里也可能已经有数：那是真的数，照样画
fn spark(h: &Hourly, now_ms: u64) -> Vec<Spark> {
    let peak = h
        .tokens
        .iter()
        .copied()
        .max()
        .unwrap_or(0)
        .max(SPARK_MIN_PEAK) as f64;
    let now = (now_ms as i64 - h.from_ms).div_euclid(HOUR_MS);
    h.tokens
        .iter()
        .enumerate()
        .map(|(k, &t)| {
            let height = (t as f64 / peak).min(1.0);
            if t <= 0 {
                Spark::Empty
            } else if k as i64 == now {
                Spark::Now(height)
            } else {
                Spark::Past(height)
            }
        })
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Quota {
    pub provider: String,
    pub windows: Vec<Window>,
    /// 可用的额度重置卡。只在额度用完之后问过才有
    pub reset_credits: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Window {
    /// 上游给的窗口名：`5h` / `weekly` / `30d`…，写法见 [`window_label`]
    pub window: String,
    pub used_percent: f64,
    pub resets_at_ms: Option<u64>,
    /// 上游的原词：`allowed` / `allowed_warning` / `rejected`
    pub status: Option<String>,
    /// 积分制套餐（GLM Coding Plan）这个窗口的积分。别的窗口没有
    pub credits: Option<QuotaCredits>,
}

/// 积分制套餐一个额度窗口的总额、已用、剩余，**都是上游给的原数**：剩余不是总额减已用
/// 算出来的，三个数不一定对得上，显示剩余就显示它说的剩余
#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct QuotaCredits {
    pub total: f64,
    pub used: f64,
    pub remaining: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Live {
    pub id: u64,
    /// 请求头认出来的应用（`claude-code`）。认不出来是 None
    pub app: Option<String>,
    /// 网关密钥的名字
    pub key: String,
    pub model: String,
    /// 开始的时刻，**这台机器的时钟**：由 core 报的「已经跑了多久」推回来的，
    /// 和 `Snapshot::now_ms` 相减就是已跑时长
    pub started_ms: u64,
    /// 这个请求此刻每秒生成多少 token。**第一个 token 之前、非流式的没有**；开了口又停下来
    /// 不吐字的是 0
    pub rate: Option<u32>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum Level {
    Info,
    Warning,
    Critical,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NoticeLine {
    pub key: String,
    pub level: Level,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Group {
    pub name: String,
    pub members: Vec<String>,
    pub selected: Option<String>,
}

/// 点了之后做什么
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Action {
    OpenMain,
    /// 打开主界面并落到这一页（`upstreams`、`dashboard`…）
    Open(std::borrow::Cow<'static, str>),
    /// 打开流量页并展开这一条
    OpenRequest(u64),
    /// 落到能处理这条提醒的那一页，并标为已读
    OpenNotice(String),
    AllNotices,
    /// 清空全部提醒，不打开主窗口。
    ClearNotices,
    Settings,
    CopyAddress,
    CopyKey,
    SelectGroup {
        group: String,
        provider: String,
    },
    RestartGateway,
    /// 连着远程、连不上时：马上再连一次
    RetryConnection,
    /// 切到这个连接。本机直接切；远程要先试连、确认，在主界面里做
    SwitchConnection(String),
    CheckUpdates,
    InstallUpdate,
    Quit,
}

/// 一个额度窗口有多要紧：菜单里的额度条按它上色，悬停提示挑最要紧的那个说。
/// **越往下越要紧**：比较的顺序就是这个顺序。
///
/// **菜单栏上的那一块不按它变色**：一家上游没额度了，别家照样在转发，菜单栏红
/// 着是在为一件不一定要紧的事喊叫 —— 哪家紧张、哪家用完，点开菜单看每一行
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tone {
    #[default]
    Normal,
    /// 额度紧张
    Warn,
    /// 额度用完
    Full,
}

/// 菜单栏上的那一块
#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    pub style: Style,
    /// 上面一行今日 token，下面一行此刻的生成速度。**None 画成两道破折号**：还不知道
    pub numbers: Option<(String, String)>,
    /// 正在启动，或者不在运行
    pub dim: bool,
    /// 有请求在跑：标识上走流光，仅数值时数字左边一个圆点
    pub busy: bool,
    /// 不在运行：红色角标（仅数值时破折号变红）
    pub alert: bool,
    /// 悬停提示，旁白读的也是它
    pub tooltip: String,
}

/// 状态前面那个点的颜色
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateTone {
    Ok,
    Busy,
    Warn,
    Bad,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WindowRow {
    pub label: String,
    /// None：重置时刻已经过了，手上的百分比不再是现状，条是空的
    pub percent: Option<f64>,
    pub reset: String,
    pub tone: Tone,
    /// 条下面那一行小字：积分制套餐的窗口还剩多少积分（「剩余 1,976 / 2,000 积分」）。
    /// 别的窗口、已经重置过的窗口没有
    pub detail: Option<String>,
}

impl WindowRow {
    /// 右边那一段：「31% · 4 天后重置」。重置过的只有「已重置」，不知道几时重置的只有百分比
    pub fn right(&self) -> String {
        match (self.percent, self.reset.is_empty()) {
            (Some(p), false) => format!("{}% · {}", p.round() as i64, self.reset),
            (Some(p), true) => format!("{}%", p.round() as i64),
            (None, _) => self.reset.clone(),
        }
    }

    /// 只能写一行字的地方（别的平台的托盘）：「chatgpt 每周 31% · 4 天后重置」，积分制套餐
    /// 的窗口在后面括上还剩多少
    pub fn line(&self, provider: &str) -> String {
        let line = format!("{provider} {} {}", self.label, self.right());
        match &self.detail {
            Some(d) => tr!(
                format!("{line}（{d}）"),
                format!("{line} ({d})");
                format!("{line}（{d}）"),
                format!("{line} ({d})"),
                format!("{line} ({d})"),
            ),
            None => line,
        }
    }
}

/// 「今日」那一块大字下面那一行里的一段
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meta {
    pub text: String,
    /// 失败数：用红字
    pub failed: bool,
}

/// 「今日」那一块：网关在运行时，菜单里打开主界面之后的第一样东西。上面一行左边「今日」、
/// 右边网关的状态；中间是今天的 token，大字；下面一行是次数、失败、费用；右边是今天每小时
/// 的 token
#[derive(Debug, Clone, PartialEq)]
pub struct Dash {
    pub title: String,
    /// 「运行中」，和它前面那个点的颜色
    pub state: String,
    pub tone: StateTone,
    /// 连着远程时那台服务器的名字，跟在状态后面。原来写在状态头上，状态头没了
    pub server: Option<String>,
    /// 此刻的生成速度「42 token/秒」，有请求在跑时才有
    pub rate: Option<String>,
    /// 今天的 token，大字。**没问到是破折号**，不是 0
    pub value: String,
    pub unit: String,
    /// 大字下面那一行，分段给：画的时候用「 · 」连起来，失败数是红的。没问到是空的
    pub meta: Vec<Meta>,
    /// 金额里缺着什么（「3 条无法计价」）。放得下才跟在那一行后面，放不下就只在悬停提示里
    pub note: Option<String>,
    /// 今天每小时的 token。没问到不画
    pub spark: Option<Vec<Spark>>,
    /// 监听设置没换成的原因：这一块最后一行橙字
    pub warn: Option<String>,
    /// 悬停提示：大字是取整过的，这里写准数，和那一行可能放不下的小字
    pub tooltip: Option<String>,
    pub action: Action,
}

impl Dash {
    /// 右上角那一句：「运行中 · office-mac · 42 token/秒」
    pub fn state_line(&self) -> String {
        [Some(&self.state), self.server.as_ref(), self.rate.as_ref()]
            .into_iter()
            .flatten()
            .cloned()
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// 大字下面那一行：「128 次 · 失败 2 · $3.47」
    pub fn meta_line(&self) -> String {
        self.meta
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// 只能写一行字的地方（别的平台的托盘）：「今日 1.2M token · 128 次 · $3.47」。那边没有
    /// 悬停提示，金额缺着什么括在后面
    pub fn line(&self) -> String {
        let mut line = format!("{} {} {}", self.title, self.value, self.unit);
        if !self.meta.is_empty() {
            line.push_str(" · ");
            line.push_str(&self.meta_line());
        }
        match &self.note {
            Some(n) => tr!(
                format!("{line}（{n}）"),
                format!("{line} ({n})");
                format!("{line}（{n}）"),
                format!("{line} ({n})"),
                format!("{line} ({n})"),
            ),
            None => line,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubItem {
    pub title: String,
    pub checked: bool,
    pub action: Action,
    /// 前面隔一条线
    pub sep_before: bool,
}

/// 菜单项的快捷键：NSMenuItem 的 `keyEquivalent`（小写字母、数字、符号，或功能键那几个私用区
/// 的字）和修饰键
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub equivalent: String,
    pub control: bool,
    pub option: bool,
    pub shift: bool,
    pub command: bool,
}

impl Key {
    fn command(equivalent: &str) -> Self {
        Self {
            equivalent: equivalent.into(),
            control: false,
            option: false,
            shift: false,
            command: true,
        }
    }

    /// 系统菜单右边画出来的样子（`⌃⌥H`、`⌘,`），修饰键按 ⌃⌥⇧⌘ 的顺序。预览图用
    pub fn label(&self) -> String {
        let mut out = String::new();
        for (on, glyph) in [
            (self.control, '⌃'),
            (self.option, '⌥'),
            (self.shift, '⇧'),
            (self.command, '⌘'),
        ] {
            if on {
                out.push(glyph);
            }
        }
        out.push_str(&self.equivalent.to_uppercase());
        out
    }

    /// 呼出快捷键写在菜单上的样子。按物理键位记的主键换成 `keyEquivalent` 的字；换不出来的
    /// 不写
    fn of(c: &crate::hotkey::Combo) -> Option<Self> {
        let code = c.code.as_str();
        let equivalent = if let Some(k) = code.strip_prefix("Key") {
            k.to_ascii_lowercase()
        } else if let Some(d) = code.strip_prefix("Digit") {
            d.to_string()
        } else if let Some(n) = code.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
            // NSF1FunctionKey 起一个挨一个
            char::from_u32(0xF704 + n - 1)?.to_string()
        } else {
            let ch = match code {
                "Space" => ' ',
                "ArrowUp" => '\u{F700}',
                "ArrowDown" => '\u{F701}',
                "ArrowLeft" => '\u{F702}',
                "ArrowRight" => '\u{F703}',
                "Insert" => '\u{F727}',
                "Delete" => '\u{F728}',
                "Home" => '\u{F729}',
                "End" => '\u{F72B}',
                "PageUp" => '\u{F72C}',
                "PageDown" => '\u{F72D}',
                "Backquote" => '`',
                "Minus" => '-',
                "Equal" => '=',
                "BracketLeft" => '[',
                "BracketRight" => ']',
                "Backslash" => '\\',
                "Semicolon" => ';',
                "Quote" => '\'',
                "Comma" => ',',
                "Period" => '.',
                "Slash" => '/',
                _ => return None,
            };
            ch.to_string()
        };
        Some(Self {
            equivalent,
            control: c.ctrl,
            option: c.alt,
            shift: c.shift,
            command: c.meta,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// 稳定的名字：菜单开着时按它就地更新，不重建
    pub id: String,
    /// SF Symbol
    pub icon: Option<&'static str>,
    pub title: String,
    /// 标题右边的淡色文字
    pub right: Option<String>,
    pub enabled: bool,
    pub action: Option<Action>,
    /// 标题右边写着的快捷键：菜单开着时按它也一样（`,`、`q` 配 ⌘；「打开主界面」是呼出快捷键）
    pub key: Option<Key>,
    pub submenu: Vec<SubItem>,
    /// 图标用强调色（有新版本）
    pub accent: bool,
}

impl Item {
    fn new(id: &str, icon: &'static str, title: impl Into<String>, action: Action) -> Self {
        Self {
            id: id.to_string(),
            icon: Some(icon),
            title: title.into(),
            right: None,
            enabled: true,
            action: Some(action),
            key: None,
            submenu: Vec::new(),
            accent: false,
        }
    }
    fn right(mut self, right: impl Into<String>) -> Self {
        self.right = Some(right.into());
        self
    }
    fn key(mut self, key: &str) -> Self {
        self.key = Some(Key::command(key));
        self
    }
    fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    /// 网关不在运行：点和状态，下面一行橙字说为什么
    Status {
        state: String,
        tone: StateTone,
        /// 连着远程时那台服务器的名字
        server: Option<String>,
        reason: Option<String>,
    },
    /// 网关在运行：「今日」那一块
    Today(Box<Dash>),
    Separator,
    Section {
        title: String,
        right: Option<String>,
        action: Option<Action>,
    },
    Notice {
        level: Level,
        title: String,
        body: String,
        action: Action,
    },
    /// 一个额度窗口一行：上面是上游、窗口名、用了多少、几时重置，下面一根通栏的条
    Quota {
        provider: String,
        window: WindowRow,
        action: Action,
    },
    /// 一个在跑的请求：谁、哪个模型，右边是此刻的速度（开口之前没有）和已跑时长
    Live {
        app: String,
        model: String,
        /// 「42 t/s」。第一个 token 之前、非流式的没有
        rate: Option<String>,
        elapsed: String,
        action: Action,
    },
    Item(Item),
}

impl Row {
    /// 行的样子：种类加稳定的名字。**样子没变就就地改**，变了才重建菜单
    pub fn shape(&self) -> String {
        match self {
            // 原因可能折成两行，行高跟着字走：字变了就重建（只在状态变了、换了语言时）
            Row::Status { reason, .. } => format!("status:{}", reason.as_deref().unwrap_or("")),
            Row::Today(d) => format!("today:{}", d.warn.as_deref().unwrap_or("")),
            Row::Separator => "sep".into(),
            Row::Section { title, action, .. } => format!("section:{title}:{}", action.is_some()),
            Row::Notice { action, .. } => format!("notice:{action:?}"),
            // 带小字的窗口高一截：带不带小字也是样子的一部分
            Row::Quota {
                provider, window, ..
            } => format!(
                "quota:{provider}:{}:{}",
                window.label,
                if window.detail.is_some() { '+' } else { '-' }
            ),
            Row::Live { action, .. } => format!("live:{action:?}"),
            Row::Item(i) => format!("item:{}:{}", i.id, i.submenu.len()),
        }
    }
}

/// 最多列几条提醒。再多就是一张清单了，那该去主界面看
pub const MAX_NOTICES: usize = 3;
/// 最多列几个进行中的请求
pub const MAX_LIVE: usize = 5;
/// 额度用到多少算紧张（悬停提示挑窗口时用）。**上游说快到了的，不管用了多少都算**
pub const WARN_PERCENT: f64 = 90.0;
/// 菜单里的额度条从多少开始变橙
pub const BAR_WARN_PERCENT: f64 = 80.0;

/// 照着快照定下菜单栏和菜单。
pub fn build(s: &Snapshot, style: Style) -> (Bar, Vec<Row>) {
    (bar(s, style), rows(s))
}

fn bar(s: &Snapshot, style: Style) -> Bar {
    let running = s.gateway.running();
    let tight = tightest(s);
    Bar {
        style,
        numbers: if running {
            // 费用不上菜单栏（用户说金额没什么用），在点开的菜单和悬停提示里。速度是此刻的：
            // 没有在跑的请求、在跑却都还没开始生成，都是 0 t/s，不写破折号
            s.today
                .as_ref()
                .map(|t| (tokens_short(t.tokens), rate_short(s.rate.unwrap_or(0))))
        } else {
            // 不在运行时，上一次的数字已经不代表现在：画破折号，不画一个凝固的旧值
            None
        },
        dim: !running,
        busy: running && s.in_progress() > 0,
        alert: !running && !matches!(s.gateway, Gateway::Starting),
        tooltip: tooltip(s, tight),
    }
}

/// 还在当前的窗口里最紧张的那个，悬停提示说的就是它。**先比要紧程度，再比用了多少**：
/// 上游说快到了、说已经拒绝的那个窗口，用得再少也比一个用了 89% 的要紧 —— 只比百分比
/// 的话，悬停提示说的就是另一个窗口。**过了重置时刻的不算**：手上的百分比是重置之前的，
/// 下一个请求才会带来新的
fn tightest(s: &Snapshot) -> Option<(&str, &Window)> {
    s.quotas
        .iter()
        .flat_map(|q| q.windows.iter().map(move |w| (q.provider.as_str(), w)))
        .filter(|(_, w)| current(w, s.now_ms))
        .max_by(|a, b| {
            bar_tone(a.1)
                .cmp(&bar_tone(b.1))
                .then(a.1.used_percent.total_cmp(&b.1.used_percent))
        })
}

fn current(w: &Window, now_ms: u64) -> bool {
    w.resets_at_ms.is_none_or(|at| at > now_ms)
}

fn exhausted(w: &Window) -> bool {
    w.status.as_deref() == Some("rejected") || w.used_percent >= 100.0
}

fn bar_tone(w: &Window) -> Tone {
    if exhausted(w) {
        Tone::Full
    } else if w.status.as_deref() == Some("allowed_warning") || w.used_percent >= WARN_PERCENT {
        Tone::Warn
    } else {
        Tone::Normal
    }
}

fn window_tone(w: &Window) -> Tone {
    if exhausted(w) {
        Tone::Full
    } else if w.used_percent >= BAR_WARN_PERCENT {
        Tone::Warn
    } else {
        Tone::Normal
    }
}

fn tooltip(s: &Snapshot, tight: Option<(&str, &Window)>) -> String {
    let mut parts = vec![
        "ThinkWatch Lite".to_string(),
        state_text(&s.gateway).to_string(),
    ];
    if s.gateway.running() {
        if let Some(t) = &s.today {
            parts.push(tr!(
                format!(
                    "今日 {} token，费用 {}",
                    tokens_short(t.tokens),
                    t.cost(cost_long)
                ),
                format!(
                    "{} tokens today, {} cost",
                    tokens_short(t.tokens),
                    t.cost(cost_long)
                ),
                format!(
                    "今日のトークン {}、費用 {}",
                    tokens_short(t.tokens),
                    t.cost(cost_long)
                );
                format!(
                    "今日 {} token，費用 {}",
                    tokens_short(t.tokens),
                    t.cost(cost_long)
                ),
                format!(
                    "{} tokens today, {} cost",
                    tokens_short(t.tokens),
                    t.cost(cost_long)
                ),
                format!(
                    "{} fichas hoy, {} costo",
                    tokens_short(t.tokens),
                    t.cost(cost_long)
                ),
            ));
        }
        if let Some(r) = s.rate {
            parts.push(rate_long(r));
        }
        if let Some((provider, w)) = tight {
            let percent = w.used_percent.round() as i64;
            parts.push(tr!(
                format!("{provider} {}额度已用 {percent}%", window_label(&w.window)),
                format!(
                    "{percent}% of the {} limit used on {provider}",
                    window_label(&w.window)
                ),
                format!(
                    "{provider} の{}の利用枠を {percent}% 使用",
                    window_label(&w.window)
                );
                format!("{provider} {}額度已用 {percent}%", window_label(&w.window)),
                format!(
                    "{percent}% of the {} limit used on {provider}",
                    window_label(&w.window)
                ),
                format!(
                    "{percent}% del {} límite utilizado el {provider}",
                    window_label(&w.window)
                ),
            ));
        }
        if s.in_progress() > 0 {
            parts.push(live_count(s.in_progress()));
        }
    }
    parts.join(tr!(
        "，",
        ", ",
        "、";
        "，",
        ", ",
        ", ",
    ))
}

fn state_text(g: &Gateway) -> &'static str {
    match g {
        Gateway::Starting => tr!(
            "正在启动",
            "Starting",
            "起動中";
            "正在啟動",
            "시작 중",
            "Iniciando",
        ),
        Gateway::Running => tr!(
            "运行中",
            "Running",
            "実行中";
            "執行中",
            "실행 중",
            "En ejecución",
        ),
        Gateway::SafeMode => tr!(
            "未在转发",
            "Not Forwarding",
            "転送停止中";
            "未在轉發",
            "전달 중지됨",
            "Reenvío detenido",
        ),
        Gateway::Failed => tr!(
            "无法启动",
            "Cannot Start",
            "起動できません";
            "無法啟動",
            "시작할 수 없음",
            "No se pudo iniciar",
        ),
        Gateway::Stopped => tr!(
            "未运行",
            "Not Running",
            "停止中";
            "未執行",
            "중지됨",
            "Detenido",
        ),
        Gateway::Unlinked => tr!(
            "未连接",
            "Not Connected",
            "未接続";
            "未連線",
            "연결 안 됨",
            "Sin conexión",
        ),
    }
}

fn live_count(n: usize) -> String {
    tr!(
        format!("{n} 个请求进行中"),
        if n == 1 {
            "1 request in progress".to_string()
        } else {
            format!("{n} requests in progress")
        },
        format!("処理中のリクエスト {n} 件");
        format!("{n} 個請求進行中"),
        if n == 1 {
            "1 request in progress".to_string()
        } else {
            format!("{n} requests in progress")
        },
        if n == 1 {
            "1 solicitud en curso".to_string()
        } else {
            format!("{n} solicitudes en curso")
        },
    )
}

/// 菜单从上到下。**「打开主界面」永远是第一项**，每一种状态都是：用户点开菜单最常做的就是
/// 这一件，它不该压在一堆数字下面。
///
/// 网关在运行时：打开主界面 ─ 提醒 ─ 今日、额度 ─ 进行中 ─ 策略组、复制地址和密钥 ─ 更新、
/// 设置、连接 ─ 退出。不在运行时：打开主界面 ─ 状态和能做的事 ─ 更新、设置、连接 ─ 退出
fn rows(s: &Snapshot) -> Vec<Row> {
    let mut out = vec![
        Row::Item(Item {
            key: s.hotkey.as_ref().and_then(Key::of),
            ..Item::new(
                "open",
                "macwindow",
                tr!(
                    "打开主界面",
                    "Open ThinkWatch Lite",
                    "ThinkWatch Lite を開く"
                ),
                Action::OpenMain,
            )
        }),
        Row::Separator,
    ];
    if !s.gateway.running() {
        out.push(status(s));
        // 地址、密钥、策略组都要问运行着的网关：这里只有让它重新跑起来的那几样
        match s.gateway {
            Gateway::Starting => {}
            Gateway::Unlinked => {
                out.push(Row::Item(Item::new(
                    "retry",
                    "arrow.clockwise",
                    tr!(
                        "立即重试",
                        "Retry Now",
                        "今すぐ再試行";
                        "立即重試",
                        "지금 다시 시도",
                        "Reintentar ahora",
                    ),
                    Action::RetryConnection,
                )));
                out.push(Row::Item(Item::new(
                    "why",
                    "info.circle",
                    tr!(
                        "查看原因…",
                        "Show Details…",
                        "詳細を表示…";
                        "檢視原因…",
                        "세부 정보 보기…",
                        "Ver detalles…",
                    ),
                    Action::OpenMain,
                )));
            }
            _ => {
                out.push(Row::Item(Item::new(
                    "restart",
                    "arrow.clockwise",
                    tr!(
                        "重新启动网关",
                        "Restart Gateway",
                        "ゲートウェイを再起動";
                        "重新啟動閘道器",
                        "게이트웨이 다시 시작",
                        "Reiniciar la puerta de enlace",
                    ),
                    Action::RestartGateway,
                )));
                out.push(Row::Item(Item::new(
                    "why",
                    "info.circle",
                    tr!(
                        "查看原因…",
                        "Show Details…",
                        "詳細を表示…";
                        "檢視原因…",
                        "세부 정보 보기…",
                        "Ver detalles…",
                    ),
                    Action::OpenMain,
                )));
            }
        }
        out.push(Row::Separator);
        app_items(s, &mut out);
        return out;
    }

    if s.notices_on && !s.notices.is_empty() {
        out.push(Row::Section {
            title: tr!(
                "提醒",
                "Notices",
                "通知";
                "提醒",
                "알림",
                "Avisos",
            )
            .into(),
            right: Some(
                tr!(
                    "清除全部",
                    "Clear All",
                    "すべてクリア";
                    "全部清除",
                    "모두 지우기",
                    "Limpiar todo",
                )
                .into(),
            ),
            action: Some(Action::ClearNotices),
        });
        for n in s.notices.iter().take(MAX_NOTICES) {
            out.push(Row::Notice {
                level: n.level,
                title: n.title.clone(),
                body: n.body.clone(),
                action: Action::OpenNotice(n.key.clone()),
            });
        }
        if s.notices.len() > MAX_NOTICES {
            out.push(Row::Item(Item::new(
                "all-notices",
                "bell",
                tr!(
                    format!("全部提醒（{}）…", s.notices.len()),
                    format!("All Notices ({})…", s.notices.len()),
                    format!("すべての通知（{} 件）…", s.notices.len());
                    format!("全部提醒（{}）…", s.notices.len()),
                    format!("모든 알림({}건)…", s.notices.len()),
                    format!("Todos los avisos ({})…", s.notices.len()),
                ),
                Action::AllNotices,
            )));
        }
        out.push(Row::Separator);
    }

    out.push(Row::Today(Box::new(dash(s))));
    // **报了几个窗口就画几行**：ChatGPT 有时只报每周的那一个，不假定总有 5 小时的
    for q in s.quotas.iter().filter(|q| !q.windows.is_empty()) {
        for w in &q.windows {
            out.push(Row::Quota {
                provider: q.provider.clone(),
                window: window_row(w, s.now_ms),
                action: Action::Open("upstreams".into()),
            });
        }
        let used_up = q
            .windows
            .iter()
            .any(|w| current(w, s.now_ms) && exhausted(w));
        if let Some(n) = q.reset_credits.filter(|n| used_up && *n > 0) {
            out.push(Row::Item(
                Item::new(
                    &format!("resets:{}", q.provider),
                    "arrow.counterclockwise.circle",
                    tr!(
                        "额度重置卡…",
                        "Quota Reset Credits…",
                        "利用枠リセットクレジット…";
                        "額度重置卡…",
                        "Quota Reset Credits…",
                        "Créditos de reinicio de cuotas…",
                    ),
                    Action::Open("upstreams".into()),
                )
                .right(tr!(
                    format!("可用 {n} 张"),
                    format!("{n} available"),
                    format!("{n} 件利用可能");
                    format!("可用 {n} 張"),
                    format!("{n} available"),
                    format!("{n} disponibles"),
                )),
            ));
        }
    }
    out.push(Row::Separator);

    if s.in_progress() > 0 {
        out.push(section(
            tr!(
                "进行中",
                "In Progress",
                "処理中";
                "進行中",
                "진행 중",
                "En curso",
            ),
            Some(s.in_progress().to_string()),
        ));
        for l in s.live.iter().take(MAX_LIVE) {
            out.push(Row::Live {
                app: l
                    .app
                    .as_deref()
                    .map(app_label)
                    .unwrap_or(&l.key)
                    .to_string(),
                model: l.model.clone(),
                rate: l.rate.map(rate_short),
                elapsed: elapsed(s.now_ms.saturating_sub(l.started_ms)),
                action: Action::OpenRequest(l.id),
            });
        }
        // 列不出来的那几个：超出行数的，加上排空中的旧 core 手上的（它们没有实时行）
        let shown = s.live.len().min(MAX_LIVE);
        if s.in_progress() > shown {
            let more = s.in_progress() - shown;
            out.push(Row::Item(Item {
                icon: None,
                ..Item::new(
                    "live-more",
                    "",
                    tr!(
                        format!("另有 {more} 个"),
                        format!("{more} more"),
                        format!("他 {more} 件");
                        format!("另有 {more} 個"),
                        format!("{more} more"),
                        format!("{more} más"),
                    ),
                    Action::Open("requests".into()),
                )
            }));
        }
        out.push(Row::Separator);
    }

    for g in &s.groups {
        let mut item = Item::new(
            &format!("group:{}", g.name),
            "arrow.left.arrow.right",
            g.name.clone(),
            Action::OpenMain,
        );
        item.action = None;
        item.right = g.selected.clone();
        item.submenu = g
            .members
            .iter()
            .map(|m| SubItem {
                title: m.clone(),
                checked: g.selected.as_deref() == Some(m),
                action: Action::SelectGroup {
                    group: g.name.clone(),
                    provider: m.clone(),
                },
                sep_before: false,
            })
            .collect();
        out.push(Row::Item(item));
    }
    // 右边写着要复制的那个地址：点之前就看得到
    let copy = Item::new(
        "copy-address",
        "doc.on.doc",
        tr!(
            "复制网关地址",
            "Copy Gateway Address",
            "ゲートウェイアドレスをコピー";
            "複製閘道器地址",
            "게이트웨이 주소 복사",
            "Copiar dirección de la puerta de enlace",
        ),
        Action::CopyAddress,
    );
    out.push(Row::Item(match &s.addr {
        Some(addr) => copy.right(addr.clone()),
        None => copy.disabled(),
    }));
    out.push(Row::Item(Item::new(
        "copy-key",
        "key",
        tr!(
            "复制默认密钥",
            "Copy Default Key",
            "既定のキーをコピー";
            "複製預設金鑰",
            "기본 키 복사",
            "Copiar clave predeterminada",
        ),
        Action::CopyKey,
    )));
    out.push(Row::Separator);
    app_items(s, &mut out);
    out
}

/// 网关不在运行时的那一块：点、状态（连着远程时跟着服务器的名字），下面一行说为什么
fn status(s: &Snapshot) -> Row {
    let (tone, reason) = match &s.gateway {
        Gateway::Running | Gateway::Starting => (StateTone::Busy, None),
        Gateway::SafeMode => (
            StateTone::Warn,
            Some(tr!(
                "已连续启动失败，当前只有配置和历史可用。",
                "Startup failed several times in a row. Only configuration and history are available.",
                "起動に繰り返し失敗しました。設定と履歴は引き続き利用できます。";
                "已連續啟動失敗，當前只有配置和歷史可用。",
                "Startup failed several times in a row. Only configuration and history are available.",
                "El inicio falló varias veces seguidas. Sólo la configuración y el historial están disponibles.",
            )),
        ),
        Gateway::Failed => (
            StateTone::Bad,
            Some(tr!(
                "core 程序未能运行，转发已停止。",
                "The core program could not run, so forwarding has stopped.",
                "core を実行できなかったため、転送を停止しました。";
                "core 程式未能執行，轉發已停止。",
                "core를 실행할 수 없어 요청 전달을 중지했습니다.",
                "Se detuvo el reenvío porque no se pudo ejecutar core.",
            )),
        ),
        Gateway::Stopped => (
            StateTone::Bad,
            Some(tr!(
                "转发已停止。",
                "Forwarding has stopped.",
                "転送が停止しています。";
                "轉發已停止。",
                "요청 전달이 중지되었습니다.",
                "Se detuvo el reenvío.",
            )),
        ),
        Gateway::Unlinked => (
            StateTone::Bad,
            Some(tr!(
                "正在重新连接。",
                "Reconnecting.",
                "再接続しています。";
                "正在重新連線。",
                "Reconnecting.",
                "Reconnecting.",
            )),
        ),
    };
    Row::Status {
        state: state_text(&s.gateway).to_string(),
        tone,
        server: s.remote.clone(),
        reason: reason.map(str::to_string),
    }
}

/// 「今日」那一块。**没问到时大字是破折号、下面那一行空着**：不写 0，0 是一个值
fn dash(s: &Snapshot) -> Dash {
    let t = s.today.as_ref();
    let mut meta = Vec::new();
    if let Some(t) = t {
        let n = grouped(t.requests);
        meta.push(Meta {
            text: tr!(
                format!("{n} 次"),
                if t.requests == 1 {
                    "1 request".to_string()
                } else {
                    format!("{n} requests")
                },
                format!("{n} 件");
                format!("{n} 次"),
                if t.requests == 1 {
                    "1 request".to_string()
                } else {
                    format!("{n} requests")
                },
                if t.requests == 1 {
                    "1 solicitud".to_string()
                } else {
                    format!("{n} solicitudes")
                },
            ),
            failed: false,
        });
        if t.failed > 0 {
            meta.push(Meta {
                text: tr!(
                    format!("失败 {}", t.failed),
                    format!("{} failed", t.failed),
                    format!("失敗 {} 件", t.failed);
                    format!("失敗 {}", t.failed),
                    format!("{} failed", t.failed),
                    format!("{} falló", t.failed),
                ),
                failed: true,
            });
        }
        meta.push(Meta {
            text: t.cost(cost_long),
            failed: false,
        });
    }
    Dash {
        title: tr!(
            "今日",
            "Today",
            "今日";
            "今日",
            "오늘",
            "Hoy",
        )
        .to_string(),
        state: state_text(&s.gateway).to_string(),
        tone: StateTone::Ok,
        server: s.remote.clone(),
        rate: s.rate.map(rate_long),
        value: t.map_or_else(|| "—".to_string(), |t| tokens_short(t.tokens)),
        unit: tr!(
            "token",
            if t.is_some_and(|t| t.tokens == 1) {
                "token"
            } else {
                "tokens"
            },
            "トークン";
            "token",
            if t.is_some_and(|t| t.tokens == 1) {
                "token"
            } else {
                "tokens"
            },
            if t.is_some_and(|t| t.tokens == 1) {
                "token"
            } else {
                "tokens"
            },
        )
        .to_string(),
        meta,
        note: t.and_then(Today::cost_note),
        spark: t.and(s.hourly.as_ref()).map(|h| spark(h, s.now_ms)),
        warn: s.listen_error.clone(),
        tooltip: t.map(|t| {
            let tokens = grouped(t.tokens);
            let requests = grouped(t.requests);
            let cost = t.cost(cost_long);
            let mut tip = tr!(
                format!("今日 {tokens} token，{requests} 次请求"),
                format!(
                    "{tokens} {} today, {requests} {}",
                    if t.tokens == 1 { "token" } else { "tokens" },
                    if t.requests == 1 {
                        "request"
                    } else {
                        "requests"
                    }
                ),
                format!("今日のトークン {tokens}、リクエスト {requests} 件");
                format!("今日 {tokens} token，{requests} 次請求"),
                format!(
                    "{tokens} {} today, {requests} {}",
                    if t.tokens == 1 { "token" } else { "tokens" },
                    if t.requests == 1 {
                        "request"
                    } else {
                        "requests"
                    }
                ),
                format!(
                    "{tokens} {} hoy, {requests} {}",
                    if t.tokens == 1 { "token" } else { "tokens" },
                    if t.requests == 1 {
                        "request"
                    } else {
                        "requests"
                    }
                ),
            );
            if t.failed > 0 {
                tip.push_str(&tr!(
                    format!("，失败 {} 次", t.failed),
                    format!(", {} failed", t.failed),
                    format!("、失敗 {} 件", t.failed);
                    format!("，失敗 {} 次", t.failed),
                    format!(", {} failed", t.failed),
                    format!(", {} falló", t.failed),
                ));
            }
            tip.push_str(&tr!(
                format!("，费用 {cost}"),
                format!(", {cost} cost"),
                format!("、費用 {cost}");
                format!("，費用 {cost}"),
                format!(", {cost} cost"),
                format!(", {cost} costo"),
            ));
            if let Some(note) = t.cost_note() {
                tip.push_str(&tr!(
                    format!("（{note}）"),
                    format!(" ({note})"),
                    format!("（{note}）");
                    format!("（{note}）"),
                    format!(" ({note})"),
                    format!(" {note})"),
                ));
            }
            tip
        }),
        action: Action::Open("dashboard".into()),
    }
}

fn section(title: &str, right: Option<String>) -> Row {
    Row::Section {
        title: title.to_string(),
        right,
        action: None,
    }
}

/// 菜单的后半截，每种状态都是这个样子：更新、设置、连接，隔一条线退出。**有新版本时「安装
/// 新版本」在这一组最前**，带强调色；没有时「检查更新」排在这一组最后
fn app_items(s: &Snapshot, out: &mut Vec<Row>) {
    if let Some(v) = &s.update {
        out.push(Row::Item(Item {
            accent: true,
            ..Item::new(
                "update",
                "arrow.down.circle",
                tr!(
                    format!("安装新版本 {v}…"),
                    format!("Install Version {v}…"),
                    format!("バージョン {v} をインストール…");
                    format!("安裝新版本 {v}…"),
                    format!("Install Version {v}…"),
                    format!("Instalar versión {v}…"),
                ),
                Action::InstallUpdate,
            )
        }));
    }
    out.push(Row::Item(
        Item::new(
            "settings",
            "gearshape",
            tr!(
                "设置…",
                "Settings…",
                "設定…";
                "設定…",
                "설정…",
                "Configuración…",
            ),
            Action::Settings,
        )
        .key(","),
    ));
    out.push(Row::Item(connections(s)));
    if s.update.is_none() {
        out.push(Row::Item(Item::new(
            "update",
            "arrow.down.circle",
            tr!(
                "检查更新…",
                "Check for Updates…",
                "更新を確認…";
                "檢查更新…",
                "업데이트 확인…",
                "Buscar actualizaciones…",
            ),
            Action::CheckUpdates,
        )));
    }
    out.push(Row::Separator);
    out.push(Row::Item(
        Item::new(
            "quit",
            "power",
            tr!(
                "退出 ThinkWatch Lite…",
                "Quit ThinkWatch Lite…",
                "ThinkWatch Lite を終了…";
                "退出 ThinkWatch Lite…",
                "ThinkWatch Lite 종료…",
                "Salir de ThinkWatch Lite…",
            ),
            Action::Quit,
        )
        .key("q"),
    ));
}

/// 「连接」子菜单：主窗口关着也能切。**本机永远在第一个**，任何状态下一步就能切回来
fn connections(s: &Snapshot) -> Item {
    let mut item = Item::new(
        "connections",
        "network",
        tr!(
            "连接",
            "Connection",
            "接続";
            "連線",
            "연결",
            "Conexión",
        ),
        Action::OpenMain,
    );
    item.action = None;
    let mut subs: Vec<SubItem> = s
        .connections
        .iter()
        .map(|c| SubItem {
            title: c.name.clone(),
            checked: c.current,
            action: Action::SwitchConnection(c.id.clone()),
            sep_before: false,
        })
        .collect();
    subs.push(SubItem {
        title: tr!(
            "管理连接…",
            "Manage Connections…",
            "接続を管理…";
            "管理連線…",
            "Manage Connections…",
            "Administrar conexiones…",
        )
        .to_string(),
        checked: false,
        action: Action::Settings,
        sep_before: true,
    });
    item.submenu = subs;
    item
}

fn window_row(w: &Window, now_ms: u64) -> WindowRow {
    if !current(w, now_ms) {
        // 剩多少也是重置之前的数，和百分比一起不再作数
        return WindowRow {
            label: window_label(&w.window),
            percent: None,
            reset: tr!(
                "已重置",
                "Reset",
                "リセット済み";
                "已重置",
                "Reset",
                "Reiniciar",
            )
            .to_string(),
            tone: Tone::Normal,
            detail: None,
        };
    }
    WindowRow {
        label: window_label(&w.window),
        percent: Some(w.used_percent.clamp(0.0, 100.0)),
        reset: match w.resets_at_ms {
            Some(at) => resets_in((at - now_ms) / 1000),
            None => String::new(),
        },
        tone: window_tone(w),
        detail: w.credits.map(credits_left),
    }
}

/// 窗口名，和上游页同一套写法：`5h`、`weekly` 有自己的叫法，别的按长度说（「30 天」
/// 「45 分钟」），认不出来的原样显示
pub fn window_label(window: &str) -> String {
    match window {
        "5h" => tr!(
            "5 小时",
            "5h",
            "5 時間";
            "5 小時",
            "5h",
            "5h",
        )
        .to_string(),
        "weekly" => tr!(
            "每周",
            "Weekly",
            "毎週";
            "每週",
            "Weekly",
            "Semanal",
        )
        .to_string(),
        other => match window_span(other) {
            Some((n, Span::Days)) => tr!(
                format!("{n} 天"),
                english_count(n, "day"),
                format!("{n} 日");
                format!("{n} 天"),
                english_count(n, "day"),
                english_count(n, "day"),
            ),
            Some((n, Span::Hours)) => tr!(
                format!("{n} 小时"),
                english_count(n, "hour"),
                format!("{n} 時間");
                format!("{n} 小時"),
                english_count(n, "hour"),
                english_count(n, "hour"),
            ),
            Some((n, Span::Minutes)) => tr!(
                format!("{n} 分钟"),
                english_count(n, "minute"),
                format!("{n} 分");
                format!("{n} 分鐘"),
                english_count(n, "minute"),
                english_count(n, "minute"),
            ),
            None => other.to_string(),
        },
    }
}

/// 窗口长度的单位
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Span {
    Minutes,
    Hours,
    Days,
}

/// 按长度起名的窗口有多长：`30d` 是 30 天。core 把窗口的分钟数写成 `<数>d`、`<数>h`、
/// `<数>m`，除得尽一天的按天写、除得尽一小时的按小时写（core 的 `quota::codex_window`）。
/// 不是这个写法的（`weekly`）是 None
pub(crate) fn window_span(window: &str) -> Option<(u64, Span)> {
    let unit = match window.as_bytes().last()? {
        b'd' => Span::Days,
        b'h' => Span::Hours,
        b'm' => Span::Minutes,
        _ => return None,
    };
    // 最后一个字节是 ASCII，切在它前面不会切开一个字。`parse` 认前面的 `+`，先挡掉
    let digits = &window[..window.len() - 1];
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((digits.parse().ok()?, unit))
}

/// `1 day`、`30 days`
fn english_count(n: u64, unit: &str) -> String {
    if n == 1 {
        format!("1 {unit}")
    } else {
        format!("{n} {unit}s")
    }
}

/// 积分制套餐的窗口还剩多少积分：「剩余 1,976 / 2,000 积分」，和上游页同一个写法。
/// 剩余照上游说的写，不拿总额减已用去算
fn credits_left(c: QuotaCredits) -> String {
    let (left, total) = (count(c.remaining), count(c.total));
    tr!(
        format!("剩余 {left} / {total} 积分"),
        format!("{left} / {total} credits left"),
        format!("残り {left} / {total} クレジット");
        format!("剩餘 {left} / {total} 積分"),
        format!("{left} / {total} credits left"),
        format!("{left} / {total} créditos restantes"),
    )
}

/// 积分：取整、千分位。上游给的是小数时差的不到一个，不值得占位置
fn count(n: f64) -> String {
    grouped(n.max(0.0).round() as i64)
}

/// 多久之后重置。**只给一个量级**，和上游页的写法一样：读它是为了知道今天还够
/// 不够用，不是为了对表。**取整之后再定单位**：59.5 分钟是「1 小时」，不是「60 分钟」
pub fn resets_in(secs: u64) -> String {
    let [m, h, d] = [60.0, 3600.0, 86_400.0].map(|unit| (secs as f64 / unit).round() as u64);
    let (zh, en, ja) = if secs == 0 {
        ("刚刚".to_string(), "now".to_string(), "今すぐ".to_string())
    } else if secs < 60 {
        (
            "1 分钟内".to_string(),
            "within 1 min".to_string(),
            "1 分以内に".to_string(),
        )
    } else if m < 60 {
        (
            format!("{m} 分钟后"),
            format!("in {m} min"),
            format!("{m} 分後に"),
        )
    } else if h < 24 {
        (
            format!("{h} 小时后"),
            format!("in {h} h"),
            format!("{h} 時間後に"),
        )
    } else {
        (
            format!("{d} 天后"),
            if d == 1 {
                "in 1 day".to_string()
            } else {
                format!("in {d} days")
            },
            format!("{d} 日後に"),
        )
    };
    tr!(
        format!("{zh}重置"),
        format!("Resets {en}"),
        format!("{ja}リセット");
        format!("{zh}重置"),
        format!("Resets {en}"),
        format!("Reinicia {en}"),
    )
}

/// `x` 按 `digits` 位小数写出来。**写出来的数到了 `limit` 就不算**（进位进到了下一档）：
/// 比的是写出来的那个数，所以和它怎么舍入永远一致
fn below(x: f64, digits: usize, limit: f64) -> Option<String> {
    let s = format!("{x:.digits$}");
    s.parse::<f64>().is_ok_and(|v| v < limit).then_some(s)
}

/// 菜单栏上的 token 数，和概览的写法一样：`845`、`9.8k`、`123k`、`3.1M`。
///
/// **先按这一档的精度取整，再看落在哪一档**：9,960 写一位小数是「10.0k」，那已经是下一档
/// 的「10k」；999,600 取整是「1000k」，那是「1.0M」
pub fn tokens_short(n: i64) -> String {
    let n = n.max(0);
    if n < 1_000 {
        return n.to_string();
    }
    let k = n as f64 / 1_000.0;
    if let Some(s) = below(k, 1, 10.0) {
        return format!("{s}k");
    }
    if k.round() < 1_000.0 {
        return format!("{}k", k.round() as i64);
    }
    match below(n as f64 / 1_000_000.0, 1, 1_000.0) {
        Some(s) => format!("{s}M"),
        None => format!("{:.1}B", n as f64 / 1_000_000_000.0),
    }
}

/// 菜单栏上的生成速度：`0 t/s`、`42 t/s`、`2.2k t/s`，数字和 token 数同一套写法。
/// 菜单里「进行中」每一行右边的速度也是这个写法：那一行要放下应用、模型和时长
pub fn rate_short(rate: u32) -> String {
    format!("{} t/s", tokens_short(rate.into()))
}

/// 菜单和悬停提示里的生成速度：「42 token/秒」
fn rate_long(r: u32) -> String {
    tr!(
        format!("{r} token/秒"),
        format!("{r} tokens/s"),
        format!("{r} トークン/秒");
        format!("{r} token/秒"),
        format!("{r} tokens/s"),
        format!("{r} tokens/s"),
    )
}

/// 菜单里的费用：地方够，满 $1000 之前都写到分。$999.996 写到分是「$1000.00」，那已经是
/// 满 $1000 的「$1,000」
pub fn cost_long(micros: i64) -> String {
    let d = micros.max(0) as f64 / 1_000_000.0;
    match below(d, 2, 1_000.0) {
        Some(s) => format!("${s}"),
        None => format!("${}", grouped(d.round() as i64)),
    }
}

/// 千分位
pub fn grouped(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

/// 进行中的请求已经跑了多久：`0:42`、`12:05`、`1:03:20`
pub fn elapsed(ms: u64) -> String {
    let s = ms / 1000;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// 请求头认出来的应用，和流量页同一张表
pub fn app_label(hint: &str) -> &str {
    match hint {
        "claude-code" => "Claude Code",
        "claude-desktop" => "Claude Desktop",
        "codex" => "Codex",
        "cursor" => "Cursor",
        "opencode" => "opencode",
        "aider" => "Aider",
        "zed" => "Zed",
        "continue" => "Continue",
        "antigravity-cli" => "Antigravity CLI",
        other => other,
    }
}

#[cfg(test)]
mod tests;
