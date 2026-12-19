//! 应用更新：检查、更新窗口、下载安装。「这一份由谁来更新」的判断在 `crate::update`。

use std::sync::Arc;

use tauri::{Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

#[cfg(target_os = "macos")]
use crate::dmg;
#[cfg(windows)]
use crate::gateway::restart_gateway;
use crate::{
    AppState, control::ControlClient, data_dir, error::Out, handover, i18n, notices, prefs, update,
};

/// 更新这件事的当前状态，一次说完。
///
/// 界面要问的从来不是「有没有新版本」一个问题，而是「我这一份是怎么装
/// 上来的、自动检查开着吗、手上有没有一个查到了还没装的版本」—— 分成几个
/// 命令去问，界面就得自己把答案拼成一句话，而拼错了没有东西会发现。
#[derive(serde::Serialize)]
pub struct UpdateView {
    /// 现在跑的是哪一版
    version: String,
    /// 这一份是怎么装上来的
    install: update::Install,
    /// 自动检查开着吗
    check_updates: bool,
    /// 查到了、还没装的那一版
    offer: Option<Found>,
}

pub(crate) fn update_view(app: &tauri::AppHandle) -> UpdateView {
    UpdateView {
        version: app.package_info().version.to_string(),
        install: update::kind(),
        check_updates: prefs::load(&data_dir()).check_updates,
        offer: app.state::<Updates>().offer.lock().unwrap().clone(),
    }
}

#[tauri::command]
pub fn update_state(app: tauri::AppHandle) -> UpdateView {
    update_view(&app)
}

#[tauri::command]
pub async fn set_update_check(app: tauri::AppHandle, on: bool) -> Out<UpdateView> {
    prefs::change(move |p| p.check_updates = on).await?;
    crate::client_prefs::changed(&app);
    Ok(update_view(&app))
}

/// 找到的新版本。
#[derive(Clone, serde::Serialize)]
pub struct Found {
    version: String,
    #[serde(skip_serializing)]
    notes: ReleaseNotes,
}

#[derive(Clone, Default, serde::Serialize)]
pub struct ReleaseNotes {
    zh: Option<String>,
    en: Option<String>,
}

impl ReleaseNotes {
    fn from_manifest(zh: Option<String>, raw: &serde_json::Value) -> Self {
        // Tauri 已读了标准的 notes（中文），英文在同一份清单的附加字段里。
        let en = raw
            .get("notes_en")
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        Self { zh, en }
    }
}

/// 更新在内存里的那点状态。
#[derive(Default)]
pub struct Updates {
    /// 查到了、还没装的那一版。更新窗口打开时读它，设置页也读它。
    offer: std::sync::Mutex<Option<Found>>,
    /// 正在装。**连点两下不能下载两份、替换两次。**
    installing: std::sync::atomic::AtomicBool,
}

/// 更新窗口要画的东西。
#[derive(serde::Serialize)]
pub struct OfferView {
    version: String,
    notes: ReleaseNotes,
    current: String,
    install: update::Install,
    /// Homebrew 那一档要执行的命令。**由这里给出，界面上不再写一遍** ——
    /// 两处各写一份，改了其中一处，弹窗里复制出去的就是另一条。
    command: Option<&'static str>,
}

/// 读发布页上的清单：最新的那一版比现在新吗。
///
/// 只读清单，不下载安装包。
async fn look(app: &tauri::AppHandle) -> Result<Option<Found>, String> {
    let found = updater(app)?.check().await.map_err(|e| e.to_string())?;
    Ok(found.map(|up| Found {
        version: up.version,
        notes: ReleaseNotes::from_manifest(up.body, &up.raw_json),
    }))
}

/// 更新器。查和装用的是同一个，**两处必须找 latest.json 里的同一个键**。
///
/// 绿色版指定自己的键（见 `portable::updater_target`）：它的 exe 就是安装程序里
/// 那一个，不指定的话插件按打包标记找到的是安装程序 —— 查到的版本对，下下来的却
/// 是 setup.exe，拆包这一步才失败。
fn updater(app: &tauri::AppHandle) -> Result<tauri_plugin_updater::Updater, String> {
    use tauri_plugin_updater::UpdaterExt;
    let builder = app.updater_builder();
    let builder = if crate::portable::is_portable() {
        builder.target(crate::portable::updater_target())
    } else {
        builder
    };
    builder.build().map_err(|e| e.to_string())
}

/// 从网上读一段文本。
///
/// **和更新器插件同一套 TLS。**插件在它的第一次请求之前，把 ring 装成进程
/// 默认的加密实现；这里做同样的事 —— 谁先跑到都一样，装过之后再装是空
/// 操作。
pub(crate) async fn fetch_text(url: &str) -> Result<String, String> {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
    let client = reqwest::Client::builder()
        .user_agent("ThinkWatch-Lite")
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    client
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())
}

/// 这一份现在有没有该装的新版本。查完对一下提醒列表（[`settle_notices`]）。
///
/// **Homebrew 那一档问的是 tap，不是发布页。**发版那一刻 latest.json 就有
/// 了新版本，而 cask 要等 tap 的定时任务跟上；在那之前提示用户执行
/// `brew upgrade`，他照做只会看到「已经是最新」。所以那一档以 cask 里的
/// 版本为准。
pub(crate) async fn find(app: &tauri::AppHandle) -> Result<Option<Found>, String> {
    let found = ask(app).await?;
    settle_notices(app, found.as_ref().map(|f| f.version.as_str()));
    Ok(found)
}

async fn ask(app: &tauri::AppHandle) -> Result<Option<Found>, String> {
    if update::kind() != update::Install::Homebrew {
        return look(app).await;
    }
    let current = app.package_info().version.to_string();
    let cask = fetch_text(update::CASK_URL).await?;
    let Some(version) = update::cask_version(&cask) else {
        return Err(tr!(
            "无法从 Homebrew cask 中读取版本号",
            "The version number could not be read from the Homebrew cask",
            "Homebrew cask からバージョン番号を読み取れませんでした";
            "無法從 Homebrew cask 中讀取版本號",
            "The version number could not be read from the Homebrew cask",
            "El número de versión no se pudo leer en el barril de Homebrew",
        )
        .into());
    };
    if !update::newer(version, &current) {
        return Ok(None);
    }
    // 直接提示 cask 可以安装的版本。弹窗按该版本单独取说明，不等待 latest。
    Ok(Some(Found {
        version: version.to_owned(),
        notes: ReleaseNotes::default(),
    }))
}

const RELEASES: &str = "https://github.com/ThinkWatchProject/ThinkWatch-Lite/releases";

fn check_pending(app: &tauri::AppHandle, version: &str) -> Out<()> {
    if pending_update(app).as_deref() != Some(version) || semver::Version::parse(version).is_err() {
        return Err("No matching pending update".into());
    }
    Ok(())
}

// 这里只取说明，不使用这份清单里的下载地址或签名。安装仍由更新器校验。
fn version_notes(version: &str, text: &str) -> Option<ReleaseNotes> {
    let raw: serde_json::Value = serde_json::from_str(text).ok()?;
    if raw.get("version")?.as_str()? != version {
        return None;
    }
    let zh = raw.get("notes").and_then(|v| v.as_str()).map(str::to_owned);
    Some(ReleaseNotes::from_manifest(zh, &raw))
}

#[tauri::command]
pub async fn update_notes(app: tauri::AppHandle, version: String) -> Out<ReleaseNotes> {
    check_pending(&app, &version)?;
    let url = format!("{RELEASES}/download/v{version}/latest.json");
    let text = tokio::time::timeout(std::time::Duration::from_secs(10), fetch_text(&url))
        .await
        .map_err(|_| "Release notes timed out")??;
    version_notes(&version, &text).ok_or_else(|| "Invalid release notes manifest".into())
}

#[tauri::command]
pub async fn update_open_release(app: tauri::AppHandle, version: String) -> Out<()> {
    use tauri_plugin_opener::OpenerExt;
    check_pending(&app, &version)?;
    app.opener()
        .open_url(format!("{RELEASES}/tag/v{version}"), None::<&str>)
        .map_err(|e| e.to_string().into())
}

pub(crate) const UPDATE_WINDOW: &str = "update";

/// 更新窗口有多宽。**高度跟着内容走**，宽度是定死的。
///
/// 这个数是被 Homebrew 那条命令定下来的：它要在一行里完整显示出来。一条
/// 要粘进终端去执行的命令，显示成「…upgrade --cask thinkwatc」是不行的
/// —— 用户看不全自己要执行的是什么。
pub(crate) const UPDATE_WIDTH: f64 = 480.0;

/// 更新窗口。
///
/// **一个单独的小窗，不是主窗口里的一个对话框。**这是菜单栏应用：查到新
/// 版本的那一刻，主窗口多半根本不存在 —— 为了说一句话把 1100×720 的整个
/// 界面拉起来，用户点完「稍后」还得再去关一次主窗口。
///
/// **建出来先不显示。**页面画好、量出内容的高度之后，由前端自己亮出来；
/// 否则会先闪一下白窗，再跳一下尺寸。
pub(crate) fn show_update_window(app: &tauri::AppHandle) -> tauri::Result<()> {
    if let Some(w) = app.get_webview_window(UPDATE_WINDOW) {
        return reveal_update_window(app, &w);
    }
    let b = WebviewWindowBuilder::new(app, UPDATE_WINDOW, WebviewUrl::default())
        .title(tr!(
            "软件更新",
            "Software Update",
            "ソフトウェアアップデート";
            "軟體更新",
            "소프트웨어 업데이트",
            "Actualización de software",
        ))
        .initialization_script(i18n::init_script())
        // 高度先随便给一个：网页画完量出内容有多高，再由 `update_fit` 定下来。
        // 宽度按界面大小放大（见 `window::fit`）
        .inner_size(
            UPDATE_WIDTH * crate::zoom::current().factor(),
            220.0 * crate::zoom::current().factor(),
        )
        .resizable(false)
        .minimizable(false)
        .maximizable(false)
        .center()
        .visible(false);
    // 和主窗口同一个 WebView2 数据目录，见 `window::show_main_window`
    let b = match crate::portable::webview_data_dir() {
        Some(dir) => b.data_directory(dir),
        None => b,
    };
    let w = b.build()?;
    crate::zoom::zoom_new(&w);
    Ok(())
}

/// 把更新窗口调成网页量出来的那么高。理由见 [`crate::window::fit`]
#[tauri::command]
pub fn update_fit(window: tauri::Window, height: f64) -> tauri::Result<()> {
    crate::window::fit(&window, UPDATE_WIDTH, height)
}

/// 更新窗口量完内容后才第一次呈现。
#[tauri::command]
pub fn update_reveal(window: tauri::WebviewWindow) -> tauri::Result<()> {
    if window.label() == UPDATE_WINDOW {
        reveal_update_window(window.app_handle(), &window)?;
    }
    Ok(())
}

fn reveal_update_window(
    app: &tauri::AppHandle,
    window: &tauri::WebviewWindow,
) -> tauri::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let window = window.clone();
        app.run_on_main_thread(move || {
            use objc2::MainThreadMarker;
            use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSWindow};

            let Ok(ptr) = window.ns_window() else { return };
            let mtm = MainThreadMarker::new().expect("Tauri runs this on the main thread");
            let app = NSApplication::sharedApplication(mtm);
            // SAFETY: Tauri returns this window's NSWindow and we are on the main thread.
            let window = unsafe { &*ptr.cast::<NSWindow>() };
            // 只在菜单栏时是 Accessory。先在主线程切换应用状态，再激活并排列窗口。
            let _ = app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);
            window.makeKeyAndOrderFront(None);
            // macOS 可能延迟或拒绝激活应用，仍把用户点开的更新窗口排到前面。
            if !app.isActive() {
                window.orderFrontRegardless();
            }
        })
    }
    #[cfg(not(target_os = "macos"))]
    crate::window::reveal(app, window)
}

/// 新版本那条提醒的种类。键是 `update:<版本号>`，一个版本一条：查到更新的一版是新的
/// 一件事，要再说一次。点开它拉起的是更新窗口，不是主界面的某一页
pub(crate) const UPDATE_NOTICE: &str = "update";

fn update_key(version: &str) -> String {
    format!("{UPDATE_NOTICE}:{version}")
}

/// 这条提醒是不是新版本那一条
pub(crate) fn is_update_notice(key: &str) -> bool {
    key.split(':').next() == Some(UPDATE_NOTICE)
}

/// 收起新版本的提醒，`keep` 那一版的除外。
///
/// **提醒跟着手上查到的那一版走**（[`Updates::offer`]，只在内存里）：点开它要拉得起
/// 更新窗口，窗口里装的就是那一版。查到了更新的一版，旧的那条收起；查过没有新版本
/// （装好了、发布撤了），全部收起
fn settle_notices(app: &tauri::AppHandle, keep: Option<&str>) {
    if let Some(n) = app.try_state::<Arc<notices::Notices>>() {
        forget_updates(&n, keep);
    }
}

fn forget_updates(n: &Arc<notices::Notices>, keep: Option<&str>) {
    let keep = keep.map(update_key);
    let at = notices::now_ms();
    for k in n.list().into_iter().map(|x| x.key) {
        if is_update_notice(&k) && Some(&k) != keep.as_ref() {
            n.ingest(notices::Signal::cleared(k), at);
        }
    }
}

/// 启动时收起上一次留下的新版本提醒：查到的那一版只在内存里，重启就没了，留着的那条
/// 点开是一扇空的更新窗口。还没装的话，下一次检查（[`UPDATE_FIRST_LOOK`]）查到了再说
pub(crate) fn forget_update_notices(n: &Arc<notices::Notices>) {
    forget_updates(n, None);
}

/// 把查到的版本记下来。菜单里的「检查更新」跟着换成「安装新版本」
pub(crate) fn record(app: &tauri::AppHandle, found: Found) {
    *app.state::<Updates>().offer.lock().unwrap() = Some(found.clone());
    let _ = app.emit("update-found", found);
    if let Some(st) = app.try_state::<AppState>() {
        st.menubar.notify_one();
    }
}

/// 用户自己点了检查：查到了就把更新窗口拉起来 —— 他在等这个结果。
pub(crate) fn present(app: &tauri::AppHandle, found: Found) {
    record(app, found);
    if let Err(e) = show_update_window(app) {
        tracing::error!("更新窗口打不开：{e}");
    }
}

/// 自动检查查到了：**记一条提醒**，点开才拉起更新窗口。
///
/// 这一刻用户在做别的事；一扇自己冒出来、抢走焦点的窗口是打断，通知不是。提醒设成
/// 系统通知的，照样弹一条；只在应用内的，铃铛里有这一条。关掉提醒的，就只剩菜单里那一项
/// 「安装新版本」和设置页。
///
/// **同一版只说一次**：每天查到它一次，列表里已经有这一条就不再动它 —— 不涨次数、
/// 不挪到最前，看过的还是看过
pub(crate) fn notify_update(app: &tauri::AppHandle, found: Found) {
    let version = found.version.clone();
    record(app, found);
    if let Some(n) = app.try_state::<Arc<notices::Notices>>() {
        tell_update(&n, &version);
    }
}

fn tell_update(n: &Arc<notices::Notices>, version: &str) {
    let key = update_key(version);
    if n.list().iter().any(|x| x.key == key) {
        return;
    }
    n.ingest(update_signal(version), notices::now_ms());
}

fn update_signal(version: &str) -> notices::Signal {
    notices::Signal::raised(
        update_key(version),
        notices::Level::Info,
        tr!(
            format!("ThinkWatch Lite {version} 可用"),
            format!("ThinkWatch Lite {version} Is Available"),
            format!("ThinkWatch Lite {version} を利用できます");
            format!("ThinkWatch Lite {version} 可用"),
            format!("ThinkWatch Lite {version}을(를) 사용할 수 있습니다"),
            format!("ThinkWatch Lite {version} está disponible"),
        ),
    )
    .body(tr!(
        "点按此提醒进行更新。",
        "Click to update.",
        "クリックして更新します。";
        "點按此提醒進行更新。",
        "클릭하여 업데이트하세요.",
        "Haz clic para actualizar.",
    ))
    .tell()
    .now()
}

/// 查到了、还没装的那一版（菜单里「安装新版本」要写版本号）
pub(crate) fn pending_update(app: &tauri::AppHandle) -> Option<String> {
    app.try_state::<Updates>()?
        .offer
        .lock()
        .ok()?
        .as_ref()
        .map(|f| f.version.clone())
}

/// 菜单里点了「安装新版本」：把更新窗口再拉起来
pub(crate) fn show_pending_update(app: &tauri::AppHandle) {
    if let Err(e) = show_update_window(app) {
        tracing::error!("更新窗口打不开：{e}");
    }
}

/// 菜单里的「检查更新…」和设置页「关于」里的「检查更新」查的是同一处
pub(crate) async fn find_update(app: &tauri::AppHandle) -> Result<Option<Found>, String> {
    find(app).await
}

pub(crate) fn present_update(app: &tauri::AppHandle, found: Found) {
    present(app, found);
}

/// 设置页的「检查更新」。查到了就把更新窗口拉起来。
#[tauri::command]
pub async fn update_check(app: tauri::AppHandle) -> Out<Option<Found>> {
    let found = find(&app).await?;
    if let Some(f) = &found {
        present(&app, f.clone());
    }
    Ok(found)
}

/// 设置页的「更新到 x…」：已经查到了一版，把更新窗口拉起来。
///
/// **不再联网问一遍**（`update_check` 会）：那一版已经记在这里，再问一遍只会让这个
/// 按钮在没网的时候失灵，而窗口里的「下载并安装」反正会自己去取。
///
/// **`async`**：更新窗口要在这里建出来，同步命令在 Windows 上跑在 WebView2 的回调里，
/// 在那里建窗口会死锁（Tauri 的 `WebviewWindowBuilder::new` 写明了）
#[tauri::command]
pub async fn update_show(app: tauri::AppHandle) -> Out<()> {
    if pending_update(&app).is_none() {
        return Err(tr!(
            "尚无可安装的新版本",
            "No new version is waiting to be installed",
            "インストールできる新しいバージョンはありません";
            "尚無可安裝的新版本",
            "설치할 새 버전이 없습니다.",
            "No hay ninguna versión nueva para instalar.",
        )
        .into());
    }
    show_update_window(&app).map_err(|e| e.to_string().into())
}

/// 更新窗口打开时来读：要画的是哪一版、这一份该怎么装。
#[tauri::command]
pub fn update_pending(app: tauri::AppHandle) -> Option<OfferView> {
    let found = app.state::<Updates>().offer.lock().unwrap().clone()?;
    let install = update::kind();
    Some(OfferView {
        version: found.version,
        notes: found.notes,
        current: app.package_info().version.to_string(),
        install,
        command: (install == update::Install::Homebrew).then_some(update::BREW_UPGRADE),
    })
}

/// 把 Homebrew 的更新命令放进剪贴板。
///
/// **在 Rust 这边写，不用网页的剪贴板接口。**后者要看 webview 给不给写入
/// 权限，给不给、什么时候给，各个平台和版本不一样；被拒的时候它什么都不
/// 做 —— 而对一个「一键复制」的按钮，点了没反应是它唯一不能有的表现。
///
/// 命令由这里给出，不从界面传进来：webview 只能复制这一条，拿不到一个
/// 往剪贴板里写任意内容的口子。
#[tauri::command]
pub fn update_copy_command(app: tauri::AppHandle) -> Out<()> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    app.clipboard()
        .write_text(update::BREW_UPGRADE)
        .map_err(|e| e.to_string().into())
}

/// 等手上的请求结束，最多等多久。
///
/// 一次带长思考的回答流上一两分钟是常事；等得比这更久，多半是一直有新
/// 请求接上来 —— 那时候不重启，更新就永远不会发生，而用户按过「下载并
/// 安装」，他要的是它发生。
pub(crate) const DRAIN_LIMIT: std::time::Duration = std::time::Duration::from_secs(180);

/// 更新走到了哪一步。更新窗口按它换文案。
#[derive(Clone, serde::Serialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub(crate) enum Step {
    Downloading,
    Waiting { in_flight: usize },
    Installing,
    Restarting,
}

/// 等请求结束时问一次网关的状态最多等多久。**答不上来就当问不到**：卡住的 core 不该
/// 让等它的那一方（装更新、让位给另一个位置的程序）也跟着卡住
const STATUS_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// 等网关手上的请求都结束。
///
/// **重启会掐断所有还没结束的流**：一个正在吐字的 Claude Code 任务，那段
/// 输出就没了，那个请求得从头再发一次。等计数归零，重启就落在两个请求
/// 之间的空档里。
///
/// 问不到（core 不在跑、控制面没答应、[`STATUS_WAIT`] 内没回话）就不等 —— 没有
/// 网关，也就没有要保护的请求。
pub(crate) async fn wait_for_quiet(control: &ControlClient, on_wait: impl Fn(usize)) {
    let started = std::time::Instant::now();
    let mut waited = false;
    loop {
        let s = match tokio::time::timeout(STATUS_WAIT, control.status()).await {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => {
                tracing::info!("等请求结束：问不到网关的状态，不等（{e:#}）");
                return;
            }
            Err(_) => {
                tracing::warn!("等请求结束：网关 {STATUS_WAIT:?} 内没回话，不等");
                return;
            }
        };
        if s.in_flight == 0 {
            if waited {
                tracing::info!("等请求结束：都结束了，等了 {:?}", started.elapsed());
            }
            return;
        }
        if started.elapsed() >= DRAIN_LIMIT {
            tracing::warn!(
                "等请求结束：等了 {DRAIN_LIMIT:?} 还有 {} 个请求没结束，不再等",
                s.in_flight
            );
            return;
        }
        if !waited {
            tracing::info!("等请求结束：网关手上还有 {} 个请求", s.in_flight);
            waited = true;
        }
        on_wait(s.in_flight);
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}

/// 下载、替换、请 core 等接替者（arm）、重启。**按一次之后不再问任何问题。**
///
/// **Homebrew 装的一律拒绝。**理由在 `update` 模块开头。这里再挡一次，是
/// 因为这是一条策略 —— 只靠界面上那个按钮不显示来维持，等于让一次渲染的
/// 疏忽去降级用户的安装。
///
/// **不再等手上的请求结束**：旧 core arm 之后脱离这个进程接着服务，新版起来的 core 接过
/// 监听，旧的做完手上的请求再走（见 `handover`）。arm 不上（core 太旧、登录进行中、安全
/// 模式）才退回以前的做法：等请求结束、停掉 core、重启（[`hand_over_or_stop`]）。
///
/// **先替换，再 arm。**arm 之后旧 core 只等接替者一段时间（缺省 120 秒），替换要是在那之后
/// 才完成（macOS 上要等用户输管理员密码），它就当新版没起来、自己排空退出了。代价是退回
/// 现行流程时，等请求结束的那几分钟里磁盘上已经是新版：这期间 core 万一崩溃，守护拉起的是
/// 新版的 core，界面要到重启之后才对得上 —— 只在 arm 不上又恰好崩溃时才会遇到。
#[tauri::command]
pub async fn update_install(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    hub: tauri::State<'_, Updates>,
) -> Out<()> {
    use std::sync::atomic::Ordering;

    let install = update::kind();
    if !install.can_self_update() {
        return Err(match install {
            update::Install::Homebrew => tr!(
                format!(
                    "此应用由 Homebrew 管理，请在终端中执行：{}",
                    update::BREW_UPGRADE
                ),
                format!(
                    "This app is managed by Homebrew. Run this command in Terminal: {}",
                    update::BREW_UPGRADE
                );
                format!(
                    "此應用由 Homebrew 管理，請在終端中執行：{}",
                    update::BREW_UPGRADE
                ),
                format!(
                    "This app is managed by Homebrew. Run this command in Terminal: {}",
                    update::BREW_UPGRADE
                ),
                format!(
                    "Esta aplicación es administrada por Homebrew. Ejecute este comando en Terminal: {}",
                    update::BREW_UPGRADE
                ),
            )
            .into(),
            _ => tr!(
                "开发构建不执行自动更新",
                "Development builds do not update automatically",
                "開発ビルドでは自動更新を利用できません";
                "開發構建不執行自動更新",
                "Development builds do not update automatically",
                "Las construcciones de desarrollo no se actualizan automáticamente",
            )
            .into(),
        });
    }
    if hub.installing.swap(true, Ordering::SeqCst) {
        return Err(tr!(
            "更新正在进行中",
            "An update is already in progress",
            "更新はすでに進行中です";
            "更新正在進行中",
            "이미 업데이트 중입니다.",
            "Ya hay una actualización en curso.",
        )
        .into());
    }
    // 中途失败要把标记放回去，否则再点一次会被当成「已经在进行中」
    struct Release<'a>(&'a std::sync::atomic::AtomicBool);
    impl Drop for Release<'_> {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }
    let _release = Release(&hub.installing);

    let up = updater(&app)?
        .check()
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| {
            tr!(
                "已是最新版本",
                "Already up to date",
                "最新バージョンです";
                "已是最新版本",
                "이미 최신 버전입니다.",
                "Ya está al día.",
            )
            .to_string()
        })?;

    let _ = app.emit("update-step", Step::Downloading);
    let h = app.clone();
    let bytes = up
        .download(
            move |chunk, total| {
                let _ = h.emit("update-progress", (chunk, total));
            },
            || {},
        )
        .await
        .map_err(|e| {
            tr!(
                format!("下载失败：{e}"),
                format!("Download failed: {e}"),
                format!("ダウンロードに失敗しました：{e}");
                format!("下載失敗：{e}"),
                format!("다운로드 실패: {e}"),
                format!("Error al descargar: {e}"),
            )
        })?;
    // 绿色版不跑安装程序，自己换文件夹里的两个 exe —— 见 `install_portable`
    #[cfg(windows)]
    if install == update::Install::Portable {
        return install_portable(&app, &state, bytes).await;
    }
    // 发布页上只有 DMG，插件只装 `.app.tar.gz` —— 见 `dmg`
    #[cfg(target_os = "macos")]
    let bytes = tauri::async_runtime::spawn_blocking(move || dmg::app_archive(&bytes))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| {
            tr!(
                format!("无法打开更新包：{e}"),
                format!("The update could not be opened: {e}"),
                format!("更新パッケージを開けませんでした：{e}");
                format!("無法開啟更新包：{e}"),
                format!("The update could not be opened: {e}"),
                format!("No se pudo abrir la actualización: {e}"),
            )
        })?;

    let _ = app.emit("update-step", Step::Installing);

    #[cfg(windows)]
    {
        install_windows(&app, &state, up, bytes).await?;
        // 走到这里说明插件没有照它自己说的那样退出。那就和其他平台一样，自己重启
    }
    #[cfg(not(windows))]
    {
        // Linux 上走到这里的只有 AppImage：插件原地换掉 `$APPIMAGE` 那个文件。正在跑的
        // core 不在那个文件里，在数据目录的缓存里（见 `handover::core_cache`）
        #[cfg(target_os = "linux")]
        install_blocking(up, bytes)
            .await?
            .map_err(|e| update::appimage_failure(&e))?;
        // macOS 上整个 `.app` 被换掉；正在跑的 core 已经把旧文件映射进来了，不受影响
        #[cfg(target_os = "macos")]
        install_blocking(up, bytes).await?.map_err(|e| {
            tr!(
                format!("安装失败：{e}"),
                format!("Installation failed: {e}"),
                format!("インストールに失敗しました：{e}");
                format!("安裝失敗：{e}"),
                format!("설치 실패: {e}"),
                format!("Error al instalar: {e}"),
            )
        })?;
        hand_over_or_stop(&app, &state).await;
    }
    let _ = app.emit("update-step", Step::Restarting);
    app.restart()
}

/// 换好了新版、重启之前：请本机的 core 等接替者。arm 上了返回 `true`，这一次退出不停它
/// （退出回调看 [`handover::armed`]），退出记录里也记上（[`record_exit`]）。
///
/// **arm 不上就照以前的做法**（方案 F2）：等手上的请求结束（更新窗口里显示「等待 N 个请求
/// 结束」）、停掉 core、等它真的退出 —— 否则新起来的应用会先撞上旧 core 手里的锁（见
/// `Supervisor::stop_and_wait`）。问的是本机的 core：要重启的是它，连着远程时它本来就停着，
/// arm 不上、也不用等
async fn hand_over_or_stop(app: &tauri::AppHandle, state: &AppState) -> bool {
    let armed = handover::arm(state.supervisor.control(), handover::relaunch_for(app)).await;
    let armed = handover::or_fall_back(&armed, wait_out(app, state), async {
        let _ = app.emit("update-step", Step::Restarting);
        state
            .supervisor
            .stop_and_wait(std::time::Duration::from_secs(5))
            .await;
    })
    .await;
    handover::set_armed(armed);
    armed
}

/// 退回现行流程时的「等请求结束」：更新窗口里显示还剩几个
async fn wait_out(app: &tauri::AppHandle, state: &AppState) {
    wait_for_quiet(state.supervisor.control(), |in_flight| {
        let _ = app.emit("update-step", Step::Waiting { in_flight });
    })
    .await;
}

/// Homebrew 没退出应用就把它换掉了（见 `handover::bundle_watch`）：照自动更新的样子交接、
/// 重启。重启之后照退出时的窗口状态恢复（退出回调记下的）
#[cfg(target_os = "macos")]
pub(crate) async fn restart_into_replaced(app: &tauri::AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    // 连着远程时本机的 core 停着：arm 不上，等也是立刻回来，照样重启
    hand_over_or_stop(app, &state).await;
    app.restart()
}

/// Windows 安装版：arm、把运行中的 `twcore.exe` 改名让出来、跑安装程序。
///
/// **`install` 不回来。**插件拉起新版本的安装程序之后当场 `exit(0)`，排在它后面的每一步都
/// 轮不到，退出时的那一套（记下窗口开没开、停不停 core）也轮不到 —— 所以都得挪到它前面。
///
/// **安装程序要覆盖 `twcore.exe`**：以前是先停掉它；现在 arm 上了就把它改名成
/// `twcore.old-<pid>.exe`（`handover::retire`），它照常跑到排空，安装程序在腾出来的名字上
/// 写新版本。改不了名（被别的程序占着、杀毒软件拦了）就和 arm 不上一样，退回停掉它。
///
/// 装不成（最常见的是 UAC 那一下点了「否」）：arm 过的，名字改回来、起一个同版本的 core
/// 接替它（交接，网关不断）；停过的，把停掉的网关接回来
#[cfg(windows)]
async fn install_windows(
    app: &tauri::AppHandle,
    state: &AppState,
    up: tauri_plugin_updater::Update,
    bytes: Vec<u8>,
) -> Out<()> {
    use crate::supervisor::CoreState;
    let dir = state
        .supervisor
        .binary()
        .parent()
        .map(std::path::Path::to_path_buf);
    let pid = match state.supervisor.state() {
        CoreState::Running { pid } => Some(pid),
        _ => None,
    };
    let mut retired = None;
    if let (Some(dir), Some(pid)) = (&dir, pid)
        && handover::arm(state.supervisor.control(), handover::relaunch_for(app))
            .await
            .is_ok()
    {
        match handover::retire::retire(dir, pid) {
            Ok(to) => retired = Some(to),
            Err(e) => tracing::warn!("运行中的 twcore.exe 改不了名，退回停掉它：{e}"),
        }
    }
    // arm 上了、也让出了文件才算交接；改不了名的和 arm 不上的一样退回停掉它
    let handed = match &retired {
        Some(_) => Ok(0),
        None => Err("没有 arm，或者 twcore.exe 改不了名".to_string()),
    };
    let armed = handover::or_fall_back(&handed, wait_out(app, state), async {
        let _ = app.emit("update-step", Step::Restarting);
        state
            .supervisor
            .stop_and_wait(std::time::Duration::from_secs(5))
            .await;
    })
    .await;
    handover::set_armed(armed);
    record_exit(app);
    let _ = app.emit("update-step", Step::Restarting);
    let installed = install_blocking(up, bytes)
        .await
        .and_then(|r| r.map_err(|e| e.to_string()));
    let Err(e) = installed else {
        return Ok(());
    };
    // 没装成：这次不算退出，记录删掉
    forget_exit();
    match (retired, dir) {
        (Some(aside), Some(dir)) => {
            handover::set_armed(false);
            if let Err(r) = handover::retire::restore(&dir, &aside) {
                tracing::error!("改了名的 twcore.exe 改不回来：{r}");
            }
            adopt_armed_core(app).await;
        }
        _ => resume_after_failed_update(app).await,
    }
    Err(tr!(
        format!("安装失败：{e}"),
        format!("Installation failed: {e}"),
        format!("インストールに失敗しました：{e}");
        format!("安裝失敗：{e}"),
        format!("설치 실패: {e}"),
        format!("Error al instalar: {e}"),
    )
    .into())
}

/// 绿色版的安装：拆包、arm、换掉文件夹里的两个 exe、重启。**不弹 UAC**：文件夹是用户自己
/// 解压的，启动时已经确认过能写（`portable::prepare`）。
///
/// **包先拆开看。**形状不对（见 `portable::unpack`）不该先 arm、也不该让用户白等。
///
/// 换文件本来就是改名替换（`portable::swap_in`）：正在跑的 `twcore.exe` 改名成 `.old` 照常
/// 跑到排空，所以 arm 上了就不停它。arm 不上才照以前的做法等请求结束、停掉它。
///
/// 换文件之前先记下退出时的样子（[`record_exit`]），和其他平台一样：重启之后照它恢复窗口。
/// 换不成就把改过名的文件改回来（`swap_in` 自己做）：arm 过的起一个同版本的 core 接替它，
/// 停过的把网关接回来；说清楚去哪下载。
#[cfg(windows)]
async fn install_portable(app: &tauri::AppHandle, state: &AppState, zip: Vec<u8>) -> Out<()> {
    use crate::portable;
    let package = tauri::async_runtime::spawn_blocking(move || portable::unpack(&zip))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| update::portable_failure(&e))?;

    let _ = app.emit("update-step", Step::Installing);
    let armed = hand_over_or_stop(app, state).await;
    record_exit(app);
    let swapped = tauri::async_runtime::spawn_blocking(move || portable::install(package))
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r);
    if let Err(e) = swapped {
        forget_exit();
        if armed {
            handover::set_armed(false);
            adopt_armed_core(app).await;
        } else {
            resume_after_failed_update(app).await;
        }
        return Err(update::portable_failure(&e).into());
    }
    let _ = app.emit("update-step", Step::Restarting);
    app.restart()
}

/// 更新没装成，core 却已经 arm 了（它脱离了这个进程，在等接替者）：起一个同版本的 core
/// 接替它。**交接，不是停掉再起**：网关不断，和「重新启动网关」走的是同一条路
#[cfg(windows)]
async fn adopt_armed_core(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    if let Err(e) = state.supervisor.hand_over().await {
        tracing::error!("更新没装成，也没能起一个 core 接替已经 arm 的那一个：{e:#}");
    }
}

/// 装下载好的那一份，**在阻塞线程上**。
///
/// `install` 从头到尾都是阻塞的活：macOS 上要替换的位置写不进去时，插件把管理员密码
/// 的对话框派到主线程，然后在这里干等用户的答案；Linux 上是写一整个 AppImage；Windows
/// 上要等 UAC 那一下。放在异步运行时的工作线程上，这段时间里排在那个线程上的别的任务
/// （事件流、菜单栏、心跳）都跟着停。
///
/// 外面那层错是那个线程本身没跑完（panic）；里面那层是插件给的原样，各平台照旧按自己
/// 的写法说
async fn install_blocking(
    up: tauri_plugin_updater::Update,
    bytes: Vec<u8>,
) -> Result<Result<(), tauri_plugin_updater::Error>, String> {
    tauri::async_runtime::spawn_blocking(move || up.install(&bytes))
        .await
        .map_err(|e| e.to_string())
}

/// 更新没装成，把为它停掉的网关接回来。
///
/// **先等守护循环真的退干净。**`stop_and_wait` 在 core 翻成「已停止」时就
/// 返回了，而循环要再走一步才把「正在守护」放下；这之间去拉，会被当成
/// 「守护还在，重启一下」，然后因为 core 不在跑而什么也不做。
///
/// Windows 的安装程序是先停网关再装，装不成走这里；绿色版换文件没换成也走这里。
#[cfg(windows)]
pub(crate) async fn resume_after_failed_update(app: &tauri::AppHandle) {
    use std::sync::atomic::Ordering;
    let state = app.state::<AppState>();
    for _ in 0..40 {
        if !state.supervising.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    if let Err(e) = restart_gateway(app).await {
        tracing::error!("更新没装成，网关也没能接回来：{e}");
    }
}

/// 上一个实例是怎么结束的：哪一版、什么时候、窗口开着没有。**被更新换下来、又被重新打开时，
/// 照它恢复窗口**（见 [`relaunched`]）
pub(crate) const LAST_EXIT: &str = ".last-exit";

/// 从退出到被重新打开，隔多久以内还算「更新换下来之后重开」。Homebrew 在让应用退出之前
/// 就下好了新版，退出之后只是换掉应用、再用 `open -b` 打开，前后几秒；应用自己装的更新
/// 是当场重启
const RELAUNCH_WITHIN_MS: u64 = 5 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct LastExit {
    version: String,
    at_ms: u64,
    /// 主窗口开着吗
    window: bool,
    /// 这次退出前请 core 等接替者了（见 `handover`）：接下来要么是新版被打开（自动更新的
    /// 重启、Homebrew 的 `open -b`、看到应用包被换掉之后的自己重启），要么是等不到接替者的
    /// core 把桌面端重新打开 —— 后者版本没变，**只有这个记号说得出它是被重新打开的**。
    ///
    /// 缺省 `false`：上一版写的记录没有这一项（第一次升级到带交接的版本，走的还是现行流程，
    /// 退出时写的是旧格式），读不出来就丢了那一次的窗口状态
    #[serde(default)]
    armed: bool,
}

/// 被重新打开（更新换下来之后、core 等不到接替者之后）：之前是哪一版，那时主窗口开着没有
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Relaunch {
    pub from: String,
    pub window: bool,
}

/// 这次退出是用户自己点的「退出」
static QUIT_BY_USER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 用户确认了「退出」。之后的 [`record_exit`] 不记这个实例
pub(crate) fn quitting_by_user() {
    QUIT_BY_USER.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// 退出时记下这个实例的样子，**只在退出的那一刻看得到**：Homebrew 重新打开应用时什么都
/// 不带（`open -b`，连环境变量都清空），应用自己装完更新是把原进程原样再跑一遍 —— 起来的
/// 那一份分不出自己是被更新重新打开的，还是用户点开的。
///
/// **用户自己点的「退出」不记**（旧的记录也删掉）：之后再打开是用户要打开，照常开窗口。
/// 别的退出都记 —— Homebrew 升级时用 Apple Event 让应用退出，和在 Dock 上点「退出」、注销时
/// 系统让它退出是同一条路；应用自己装完更新是先正常退出再重启。**这次退出 arm 过就记上**
/// （[`handover::armed`]）：重新打开时凭它照样恢复窗口，版本变没变都一样
pub(crate) fn record_exit(app: &tauri::AppHandle) {
    let path = data_dir().join(LAST_EXIT);
    if QUIT_BY_USER.load(std::sync::atomic::Ordering::SeqCst) {
        let _ = std::fs::remove_file(&path);
        return;
    }
    let exit = LastExit {
        version: app.package_info().version.to_string(),
        at_ms: notices::now_ms(),
        window: app
            .get_webview_window("main")
            .is_some_and(|w| w.is_visible().unwrap_or(false)),
        armed: handover::armed(),
    };
    let written = serde_json::to_vec(&exit)
        .map_err(std::io::Error::other)
        .and_then(|bytes| crate::atomic_file::write(&path, &bytes));
    if let Err(e) = written {
        tracing::warn!("记不下这次退出：{e}");
    }
}

/// 更新没装成、这次不退出了：删掉刚才记下的那一条（它标着「已 arm」，留着的话用户过一会儿
/// 自己退出又打开，会被当成更新之后重新打开）
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn forget_exit() {
    let _ = std::fs::remove_file(data_dir().join(LAST_EXIT));
}

/// 这次启动是不是被重新打开的（更新之后、core 等不到接替者之后）。启动时调一次，**读完就删**。
///
/// 三条都要满足：上一个实例不是用户自己退出的（[`record_exit`] 记下了它）、那次退出 arm 过
/// 或者那之后版本变了、离它退出没多久（[`RELAUNCH_WITHIN_MS`]）。之前没在跑的，Homebrew 不会
/// 重新打开它，之后是用户自己点开的。
///
/// **arm 过的不看版本**：core 等不到接替者时会把桌面端重新打开（Homebrew 升级失败回滚了，
/// 打开的还是这一版），那也是「之前什么样、现在什么样」。**版本变了而没 arm 的也算**：arm 不上
/// 退回现行流程的那次更新、没认出是 `brew upgrade` 的那次退出、上一版写的记录 —— 都是被更新
/// 换下来的
pub(crate) fn relaunched(dir: &std::path::Path, version: &str, now_ms: u64) -> Option<Relaunch> {
    let path = dir.join(LAST_EXIT);
    let raw = std::fs::read(&path).ok();
    let _ = std::fs::remove_file(&path);
    let exit: LastExit = serde_json::from_slice(&raw?).ok()?;
    after_update(exit, version, now_ms)
}

fn after_update(exit: LastExit, version: &str, now_ms: u64) -> Option<Relaunch> {
    let recent = now_ms.saturating_sub(exit.at_ms) <= RELAUNCH_WITHIN_MS;
    ((exit.armed || exit.version != version) && recent).then_some(Relaunch {
        from: exit.version,
        window: exit.window,
    })
}

/// 更新之后被重新打开（见 [`relaunched`]）时说一声换到了哪一版
pub(crate) fn announce_update(app: &tauri::AppHandle, from: &str) {
    use tauri_plugin_notification::NotificationExt;
    let now = app.package_info().version.to_string();
    // 和别的提醒同一个开关。总线已经建起来的话问它；启动时它还没建（这一句说在它之前），
    // 就读设置 —— 总线一会儿用的也正是这一档
    let mode = app
        .try_state::<Arc<notices::Notices>>()
        .map(|n| n.mode())
        .unwrap_or_else(|| prefs::load(&data_dir()).notices);
    let Some((title, body)) = updated_notice(from, &now, mode) else {
        return;
    };
    let _ = app.notification().builder().title(title).body(body).show();
}

/// 「已更新到 x」那一条的标题和正文；不该说就是 `None`。
///
/// **只在版本真的变了时说**（[`relaunched`] 已经筛过一遍，这里再守一道）。
///
/// **用户选了「仅在应用内」或者关掉了提醒，就不弹**，和别的告知一样（见
/// [`notices::Notices::announce`]）：它不是一件待处理的事，应用内的列表也不收它
fn updated_notice(from: &str, now: &str, mode: notices::Mode) -> Option<(String, String)> {
    if from.is_empty() || from == now || mode != notices::Mode::System {
        return None;
    }
    Some((
        tr!(
            format!("已更新到 {now}"),
            format!("Updated to {now}"),
            format!("{now} に更新しました");
            format!("已更新到 {now}"),
            format!("{now}(으)로 업데이트했습니다"),
            format!("Se actualizó a {now}"),
        ),
        tr!(
            format!("ThinkWatch Lite 已从 {from} 更新到 {now}。"),
            format!("ThinkWatch Lite was updated from {from} to {now}."),
            format!("ThinkWatch Lite を {from} から {now} に更新しました。");
            format!("ThinkWatch Lite 已從 {from} 更新到 {now}。"),
            format!("ThinkWatch Lite를 {from}에서 {now}(으)로 업데이트했습니다."),
            format!("ThinkWatch Lite se actualizó de {from} a {now}."),
        ),
    ))
}

/// 第一次检查之前先等一会儿。
///
/// **不在启动那一刻查。**冷启动那几秒 CPU 和网络都在忙别的 —— 网关要起
/// 来、控制面要连上；而「有没有新版本」晚两分钟知道，没有任何损失。
pub(crate) const UPDATE_FIRST_LOOK: std::time::Duration = std::time::Duration::from_secs(120);

/// 此后一天查一次。**版本不会一天发好几次**，查得更勤只是多几次请求。
///
/// 点过「稍后」的版本，在下一次检查时再提 —— 也就是一天之后。
pub(crate) const UPDATE_EVERY: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// 自动检查。查到了就发一条系统通知。
///
/// **开发构建不自己去查。**每次 `tauri dev` 之后两分钟弹一个窗，写代码的
/// 人学会的只是把它关掉。「检查更新」在开发构建里照样能用。
pub(crate) async fn update_loop(app: tauri::AppHandle) {
    tokio::time::sleep(UPDATE_FIRST_LOOK).await;
    loop {
        // 每一轮都重读设置 —— 用户可能在跑着的时候把它关了，那时这个
        // 循环要立刻听话，而不是等到下次启动。
        if update::kind() != update::Install::Dev && prefs::load(&data_dir()).check_updates {
            match find(&app).await {
                Ok(Some(f)) => notify_update(&app, f),
                Ok(None) => {}
                // 查不到就下次再说。**不告诉用户** —— 网络不通不是他此刻
                // 要处理的事，而一句「检查更新失败」只会打断他在做的事。
                Err(e) => tracing::debug!("检查更新：{e}"),
            }
        }
        tokio::time::sleep(UPDATE_EVERY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Lang, with_lang};
    use notices::Mode;

    #[test]
    fn release_notes_read_both_languages_from_the_same_manifest() {
        let manifest = serde_json::json!({
            "version": "2026.11.20",
            "notes": "修复路由",
            "notes_en": "Fixed routing",
            "platforms": {},
        });
        let release: tauri_plugin_updater::RemoteRelease =
            serde_json::from_value(manifest.clone()).unwrap();
        let notes = ReleaseNotes::from_manifest(release.notes, &manifest);
        assert_eq!(notes.zh.as_deref(), Some("修复路由"));
        assert_eq!(notes.en.as_deref(), Some("Fixed routing"));
    }

    #[test]
    fn older_or_malformed_manifests_can_still_offer_an_update() {
        for manifest in [serde_json::json!({}), serde_json::json!({ "notes_en": 42 })] {
            let notes = ReleaseNotes::from_manifest(Some("修复路由".into()), &manifest);
            assert_eq!(notes.zh.as_deref(), Some("修复路由"));
            assert_eq!(notes.en, None);
        }
    }

    #[test]
    fn notes_must_match_the_pending_version_even_when_the_cask_lags_behind() {
        let manifest = r#"{"version":"2026.11.20","notes":"修复路由","notes_en":"Fixed routing"}"#;
        let notes = version_notes("2026.11.20", manifest).unwrap();
        assert_eq!(notes.zh.as_deref(), Some("修复路由"));
        assert_eq!(notes.en.as_deref(), Some("Fixed routing"));
        assert!(version_notes("2026.11.19", manifest).is_none());
        assert!(version_notes("2026.11.20", r#"{"notes":"旧版"}"#).is_none());
        assert!(version_notes("2026.11.20", "not JSON").is_none());
    }

    /// 「已更新到 x」和别的告知同一个开关：**只在「系统通知」那一档弹**
    #[test]
    fn the_updated_notice_follows_the_notification_setting() {
        assert!(updated_notice("2026.9.18", "2026.9.19", Mode::System).is_some());
        assert_eq!(updated_notice("2026.9.18", "2026.9.19", Mode::App), None);
        assert_eq!(updated_notice("2026.9.18", "2026.9.19", Mode::Off), None);
    }

    /// 替换没成功（起来的还是原来那一版）、没有版本：不说
    #[test]
    fn the_updated_notice_is_only_said_when_the_version_changed() {
        assert_eq!(updated_notice("2026.9.19", "2026.9.19", Mode::System), None);
        assert_eq!(updated_notice("", "2026.9.19", Mode::System), None);
        with_lang(Lang::En, || {
            assert_eq!(
                updated_notice("2026.9.18", "2026.9.19", Mode::System),
                Some((
                    "Updated to 2026.9.19".to_string(),
                    "ThinkWatch Lite was updated from 2026.9.18 to 2026.9.19.".to_string()
                ))
            );
        });
    }

    const EXITED: u64 = 1_800_000_000_000;

    fn exit(version: &str, window: bool) -> LastExit {
        LastExit {
            version: version.into(),
            at_ms: EXITED,
            window,
            armed: false,
        }
    }

    fn armed_exit(version: &str, window: bool) -> LastExit {
        LastExit {
            armed: true,
            ..exit(version, window)
        }
    }

    /// 退出前 arm 过的（自动更新、`brew upgrade`、看到应用包被换掉之后的自己重启）：照退出
    /// 时的样子恢复。**版本没变也算** —— core 等不到接替者时把桌面端重新打开（Homebrew 升级
    /// 失败回滚了，打开的还是这一版）
    #[test]
    fn an_armed_exit_restores_the_window_even_without_a_new_version() {
        let soon = EXITED + 8_000;
        for (window, version) in [
            (false, "2026.9.23"),
            (true, "2026.9.23"),
            (false, "2026.9.22"),
        ] {
            assert_eq!(
                after_update(armed_exit("2026.9.22", window), version, soon),
                Some(Relaunch {
                    from: "2026.9.22".into(),
                    window
                }),
                "{window} {version}"
            );
        }
        // 太久之后才打开的不算，arm 过也一样
        assert_eq!(
            after_update(
                armed_exit("2026.9.22", false),
                "2026.9.22",
                EXITED + RELAUNCH_WITHIN_MS + 1
            ),
            None
        );
    }

    /// 上一版写的记录没有 `armed`：读得出来，当没 arm（版本变了照样恢复）
    #[test]
    fn a_record_from_the_previous_version_still_reads() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(LAST_EXIT),
            format!(r#"{{"version":"2026.9.22","at_ms":{EXITED},"window":false}}"#),
        )
        .unwrap();
        assert_eq!(
            relaunched(dir.path(), "2026.9.23", EXITED + 8_000).map(|r| r.window),
            Some(false)
        );
    }

    /// Homebrew 退出应用、换上新版、几秒后重新打开：照退出时的样子，窗口关着的还关着，开着
    /// 的还开着
    #[test]
    fn a_relaunch_after_an_update_keeps_the_window_as_it_was() {
        let soon = EXITED + 8_000;
        assert_eq!(
            after_update(exit("2026.9.22", false), "2026.9.23", soon),
            Some(Relaunch {
                from: "2026.9.22".into(),
                window: false
            })
        );
        assert_eq!(
            after_update(exit("2026.9.22", true), "2026.9.23", soon).map(|r| r.window),
            Some(true)
        );
    }

    /// 不算更新之后重开的：版本没变（替换没成功，或者只是退出又打开）、离退出太久（关着的
    /// 应用过后被用户点开）。**这时照常：用户点开就开窗口**
    #[test]
    fn a_launch_is_a_relaunch_only_right_after_an_update() {
        assert_eq!(
            after_update(exit("2026.9.23", false), "2026.9.23", EXITED + 8_000),
            None
        );
        assert_eq!(
            after_update(
                exit("2026.9.22", false),
                "2026.9.23",
                EXITED + RELAUNCH_WITHIN_MS + 1
            ),
            None
        );
        // 时钟往回拨过：退出的时刻在「将来」，当作刚退出
        assert!(after_update(exit("2026.9.22", false), "2026.9.23", EXITED - 5_000).is_some());
    }

    /// 退出的记录只用一次：读过就删，下一次启动不再当成更新之后重开。读不懂的也删
    #[test]
    fn the_exit_record_is_used_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(LAST_EXIT);
        std::fs::write(
            &path,
            serde_json::to_vec(&exit("2026.9.22", false)).unwrap(),
        )
        .unwrap();
        let first = relaunched(dir.path(), "2026.9.23", EXITED + 8_000);
        assert_eq!(first.map(|r| r.window), Some(false));
        assert!(!path.exists());
        assert_eq!(relaunched(dir.path(), "2026.9.23", EXITED + 9_000), None);
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(relaunched(dir.path(), "2026.9.23", EXITED + 9_000), None);
        assert!(!path.exists());
    }

    /// 记下弹出去的标题
    #[derive(Default, Clone)]
    struct Shown(Arc<std::sync::Mutex<Vec<String>>>);

    impl notices::Sink for Shown {
        fn show(&self, n: &notices::Notice) {
            self.0.lock().unwrap().push(n.title.clone());
        }
    }

    fn bus(mode: Mode) -> (Arc<notices::Notices>, Shown) {
        let shown = Shown::default();
        (
            notices::Notices::new(vec![Box::new(shown.clone())], None, mode),
            shown,
        )
    }

    /// 查到新版本：进列表（灰点，不标红），设成系统通知的也弹一条
    #[tokio::test]
    async fn a_new_version_is_listed_and_shown() {
        with_lang(Lang::Zh, || {
            let (n, shown) = bus(Mode::System);
            tell_update(&n, "2026.10.8");
            let list = n.list();
            assert_eq!(list.len(), 1);
            assert_eq!(list[0].key, "update:2026.10.8");
            assert_eq!(list[0].level, notices::Level::Info);
            assert!(list[0].notified);
            assert_eq!(*shown.0.lock().unwrap(), ["ThinkWatch Lite 2026.10.8 可用"]);
        });
    }

    #[test]
    fn japanese_update_notice_uses_japanese_copy() {
        with_lang(Lang::Ja, || {
            let (n, shown) = bus(Mode::System);
            tell_update(&n, "2026.10.8");
            assert_eq!(
                *shown.0.lock().unwrap(),
                ["ThinkWatch Lite 2026.10.8 を利用できます"]
            );
            assert_eq!(
                updated_notice("2026.10.7", "2026.10.8", Mode::System)
                    .unwrap()
                    .1,
                "ThinkWatch Lite を 2026.10.7 から 2026.10.8 に更新しました。"
            );
        });
    }

    /// 只在应用内：进列表，不弹
    #[tokio::test]
    async fn in_app_only_lists_the_new_version() {
        let (n, shown) = bus(Mode::App);
        tell_update(&n, "2026.10.8");
        assert_eq!(n.list().len(), 1);
        assert!(shown.0.lock().unwrap().is_empty());
    }

    /// 同一版第二天又查到：不再弹、不涨次数、看过的还是看过
    #[tokio::test]
    async fn the_same_version_is_said_once() {
        let (n, shown) = bus(Mode::System);
        tell_update(&n, "2026.10.8");
        n.mark_read("update:2026.10.8");
        tell_update(&n, "2026.10.8");
        let list = n.list();
        assert_eq!(list[0].count, 1);
        assert!(list[0].read);
        assert_eq!(shown.0.lock().unwrap().len(), 1);
    }

    /// 查到更新的一版：旧的那条收起，新的一版再说一次
    #[tokio::test]
    async fn a_newer_version_replaces_the_older_one() {
        let (n, shown) = bus(Mode::System);
        tell_update(&n, "2026.10.8");
        forget_updates(&n, Some("2026.10.9"));
        tell_update(&n, "2026.10.9");
        let keys: Vec<String> = n.list().into_iter().map(|x| x.key).collect();
        assert_eq!(keys, ["update:2026.10.9"]);
        assert_eq!(shown.0.lock().unwrap().len(), 2);
    }

    /// 查过没有新版本、或者重启：新版本的提醒全部收起，别的不动
    #[tokio::test]
    async fn forgetting_updates_leaves_other_notices() {
        let (n, _) = bus(Mode::App);
        tell_update(&n, "2026.10.8");
        n.ingest(
            notices::Signal::raised("quota:glm:5h", notices::Level::Warning, "额度用完").now(),
            notices::now_ms(),
        );
        forget_update_notices(&n);
        let keys: Vec<String> = n.list().into_iter().map(|x| x.key).collect();
        assert_eq!(keys, ["quota:glm:5h"]);
    }

    #[test]
    fn update_notices_are_told_apart_by_kind() {
        assert!(is_update_notice("update:2026.10.8"));
        assert!(!is_update_notice("updates:x"));
        assert!(!is_update_notice("quota:glm:5h"));
    }
}
