//! 主窗口：打开、显示、收回菜单栏，以及 `thinkwatch://` 链接。

use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

use crate::{AppState, chatgpt, i18n, import_link, notices, supervisor::CoreState};

/// 从 `on_open_url` 推迟一拍再分拣 `thinkwatch://` 链接。
///
/// macOS 上 `tauri-plugin-deep-link` 在 `RunEvent::Opened` 里同步 `emit("deep-link://new-url")`，
/// 此时 Tauri 正持有非可重入的 `PluginStore` 互斥锁，`tao` 也持有事件循环回调锁（且未置
/// `in_callback`）。`app.run_on_main_thread` 在当前已是主线程时会同步直调而非排队；主窗口
/// 已销毁（只在菜单栏运行）或尚未创建时，`show_main_window` 调 `WebviewWindowBuilder::build`
/// 会在 `prepare_pending_webview` 再次锁 `PluginStore`，主线程直接自死锁。
///
/// 经 GCD 主队列 `exec_async` 投递后，闭包必在当前回调返回、锁释放之后按 FIFO 顺序在主线程
/// 执行，菜单栏展开时也能立即执行。Windows / Linux 由 `single-instance` 回调触发（不在
/// `PluginStore::on_event` 内），且依赖先于 `single-instance` 自身 `show_main_window` 完成
/// 入队，保持直接调用。
pub(crate) fn open_urls_from_event(app: &tauri::AppHandle, urls: Vec<String>) {
    if urls.is_empty() {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        let app = app.clone();
        dispatch2::DispatchQueue::main().exec_async(move || {
            open_urls(&app, &urls);
        });
    }
    #[cfg(not(target_os = "macos"))]
    open_urls(app, &urls);
}

/// 分拣一批 `thinkwatch://` 链接：导入链接单走一路（`import_link`，校验不过就丢掉、
/// 不拉窗口），点开通知的落到那一条的页面，其余的交给授权回调
pub(crate) fn open_urls(app: &tauri::AppHandle, urls: &[String]) {
    let mut rest = Vec::new();
    for url in urls {
        if import_link::is_import(url) {
            import_link::receive(app, url);
            continue;
        }
        match notices::key_from_url(url) {
            Some(key) => notices::open_from_notification(app, &key),
            None => rest.push(url.clone()),
        }
    }
    chatgpt::handle_return(app, &rest);
}

/// 把激活令牌交给这扇窗：Wayland 上合成器只给带着有效 xdg-activation 令牌的请求
/// 把窗口提到前面（X11 上同一个调用带的是启动通知的时间戳）。排在主线程上已经
/// 排着的开窗之后，所以那时窗口已经在了。来由见 `notices/linux.rs` 模块头
#[cfg(target_os = "linux")]
pub(crate) fn activate_with_token(app: &tauri::AppHandle, label: &'static str, token: String) {
    let a = app.clone();
    let _ = app.run_on_main_thread(move || {
        use gtk::prelude::GtkWindowExt;
        if let Some(w) = a.get_webview_window(label)
            && let Ok(g) = w.gtk_window()
        {
            g.set_startup_id(&token);
        }
    });
}

/// 再次启动时带来的激活令牌，转交给已经在跑的那个实例。
///
/// 从应用菜单再点一次、浏览器把 `thinkwatch://` 交给我们，都是**新起一个进程**，
/// 令牌在这个新进程的环境变量里（`XDG_ACTIVATION_TOKEN`，X11 上是
/// `DESKTOP_STARTUP_ID`）。单实例插件只把 argv 和 cwd 转过去（2.4.5
/// `platform_impl/linux.rs` 的 `ExecuteCallback`），令牌就丢了 —— GNOME 于是
/// 不把窗口提到前面，只弹一句「ThinkWatch Lite 已就绪」。托盘不可见时（Fedora
/// 原生 GNOME），再点一次应用图标是唯一的入口，所以得把令牌带过去。
///
/// 做法：每个进程一开始就把自己的令牌放进 `$XDG_RUNTIME_DIR`（只有本用户能进）；
/// 留下来的那个实例在 setup 里清掉自己那份，之后单实例回调取到的就是新进程放的。
/// 新进程先写文件、再经 D-Bus 调回调，顺序有保证。
#[cfg(target_os = "linux")]
pub(crate) mod relaunch_token {
    use std::path::PathBuf;

    fn file() -> Option<PathBuf> {
        let dir = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
        dir.is_absolute()
            .then(|| dir.join("thinkwatch-lite.activation-token"))
    }

    /// 进程一开始调：有令牌就放下
    pub fn stash() {
        let Some(token) = std::env::var("XDG_ACTIVATION_TOKEN")
            .ok()
            .or_else(|| std::env::var("DESKTOP_STARTUP_ID").ok())
            .filter(|t| !t.is_empty())
        else {
            return;
        };
        let Some(path) = file() else { return };
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let _ = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .and_then(|mut f| f.write_all(token.as_bytes()));
    }

    /// 取走（并删掉）放着的那份
    pub fn take() -> Option<String> {
        let path = file()?;
        let token = std::fs::read_to_string(&path).ok();
        let _ = std::fs::remove_file(&path);
        token.filter(|t| !t.is_empty())
    }
}

/// 主窗口用时才建。
///
/// **「根本不创建」不是「创建后隐藏」**：后者省不了内存也省不了
/// 启动时间，而且窗口会有一帧闪烁 —— 开机的时候屏幕上什么都不该出现。
///
/// **热启动先藏着建。**关窗即销毁 webview，所以重开窗口页面要重新加载一次。
/// 开窗时 core 已经在跑（关了再开，或者开机自启之后第一次点开），启动画面
/// 就没什么可说的了：窗口建好先不露面，首屏的数据取好了界面调
/// `reveal_main_window` 再出现 —— 一出现就是完整的界面，数字也是对的。
/// 数据迟迟不到也只等 [`WARM_REVEAL_CAP`]，之后交给那一页自己的骨架。
///
/// 冷启动（core 还没到运行中）照旧马上出现，由启动画面说网关走到了哪一步。
pub(crate) fn show_main_window(app: &tauri::AppHandle) -> tauri::Result<()> {
    // 打开主窗口时立刻检查一次同步位置（方案 6.5）
    crate::sync::nudge(app);
    if let Some(w) = app.get_webview_window("main") {
        // 热启动还藏着的时候又点了一次，也是这里：不等了，直接出来
        return reveal(app, &w);
    }
    // 「core 已经在跑」按当前连接算：连着远程时本机的 core 本来就停着
    let warm = app
        .try_state::<AppState>()
        .is_some_and(|s| match s.link.state() {
            crate::connection::LinkState::Local => {
                matches!(s.supervisor.state(), CoreState::Running { .. })
            }
            state => matches!(state, crate::connection::LinkState::Connected { .. }),
        });
    // **界面大小**（见 `zoom`）：最小尺寸跟着它放大、放不下的夹在屏幕里；开窗的大小不变，
    // 比最小尺寸小时才撑大（`zoom::main_sizes`）。窗口还没建出来，不知道会落在哪块屏幕
    // 上，先按主屏算；建好之后按它实际所在的那块再定一次最小尺寸
    let zoom = crate::zoom::current();
    let room = app
        .primary_monitor()
        .ok()
        .flatten()
        .and_then(|m| crate::zoom::room_on(&m));
    let ((width, height), (min_width, min_height)) = crate::zoom::main_sizes(zoom, room);
    // **每次都放在屏幕正中**：不记窗口位置，交给系统的话 Windows 按层叠的位置摆在左上，
    // 放大后的窗口还会有一截落到屏幕外（lite#376）
    let b = WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
        .title("ThinkWatch Lite")
        .initialization_script(format!(
            "{} window.__TW_WARM__ = {warm}; window.__TW_VIBRANT__ = {VIBRANT};",
            i18n::init_script()
        ))
        .inner_size(width, height)
        .min_inner_size(min_width, min_height)
        .center()
        .visible(!warm);
    // 绿色版的 WebView2 数据放在它自己的文件夹里（见 `portable::webview_data_dir`）。
    // 三扇窗（这里、更新窗口、连接选择）要一致：同一个进程里的 WebView2 共用一个数据目录
    let b = match crate::portable::webview_data_dir() {
        Some(dir) => b.data_directory(dir),
        None => b,
    };
    // 把内容顶到标题栏里、藏掉标题：**这两样只有 macOS 有**，那里红绿灯
    // 浮在内容上，界面顶部那几处 `data-tauri-drag-region` 就是为它留的。
    // Windows 上用系统标题栏，所以那些留白按平台去掉了（见 App.tsx 里用
    // `isMac` 分开的那几处）—— 不去的话顶上会多出一条空的。
    //
    // **侧栏是系统的半透材质**（和访达、邮件的源列表同一种）：整扇窗铺一层
    // `NSVisualEffectView`（sidebar 材质，窗口失焦时跟着变灰），网页设成透明。
    // 页面只在侧栏那一块不铺底色，内容区照旧是实色（见 `index.css` 的
    // 「macOS 的半透侧栏」）。网页靠 `__TW_VIBRANT__` 知道这件事 —— 更新窗口、
    // 连接选择窗不铺材质，也就不注入它
    #[cfg(target_os = "macos")]
    let b = b
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true)
        .transparent(true)
        .effects(
            tauri::window::EffectsBuilder::new()
                .effect(tauri::window::Effect::Sidebar)
                .state(tauri::window::EffectState::FollowsWindowActiveState)
                .build(),
        );
    let w = b.build()?;
    // **建好立刻缩放**，不等网页读设置：冷启动的窗口这时已经在屏幕上了，等网页来设的话，
    // 先画出来的是 100% 的那一帧。缩放排在主线程的队列上，页面这时还没开始载入
    if zoom != crate::zoom::Zoom::default() {
        let _ = w.set_zoom(zoom.factor());
        crate::zoom::fit_main_min(&w, zoom);
    }
    if !warm {
        return reveal(app, &w);
    }
    // 保底放在这边，不交给页面：页面加载出了岔子就永远不会来叫
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(WARM_REVEAL_CAP).await;
        if let Some(w) = app.get_webview_window("main")
            && !w.is_visible().unwrap_or(true)
        {
            let _ = reveal(&app, &w);
        }
    });
    Ok(())
}

/// 主窗口的侧栏铺不铺系统的半透材质。只有 macOS 铺
const VIBRANT: bool = cfg!(target_os = "macos");

/// 热启动最多藏多久。点了之后超过这个数还没反应，会被当成没点中
pub(crate) const WARM_REVEAL_CAP: std::time::Duration = std::time::Duration::from_millis(300);

/// 热启动的界面首屏取好了，让窗口出现。
///
/// **已经出现了就什么都不做。**保底先到的话窗口已经在了，用户可能已经切到
/// 别的应用 —— 这时再 `set_focus` 就是抢焦点。
#[tauri::command]
pub fn reveal_main_window(app: tauri::AppHandle) -> Result<(), String> {
    let Some(w) = app.get_webview_window("main") else {
        return Ok(());
    };
    if w.is_visible().unwrap_or(false) {
        return Ok(());
    }
    reveal(&app, &w).map_err(|e| e.to_string())
}

pub(crate) fn reveal(app: &tauri::AppHandle, w: &tauri::WebviewWindow) -> tauri::Result<()> {
    #[cfg(target_os = "linux")]
    {
        // GTK 的 present 自己负责恢复、显示和激活。不能串联 Tauri 的 unminimize /
        // set_focus：tao 把前一步排进 GTK 队列，却在排后一步之前同步查最小化状态，
        // 那个状态还没变，焦点请求就被丢了。Wayland 也不能靠 is_minimized 判断。
        let w = w.clone();
        app.run_on_main_thread(move || {
            use gtk::prelude::*;
            match w.gtk_window() {
                Ok(g) => {
                    g.deiconify();
                    g.show_all();
                    g.present();
                }
                Err(e) => tracing::warn!("窗口无法呈现：{e}"),
            }
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        // 有窗口了就该出现在 Dock 和 ⌘Tab 里
        #[cfg(target_os = "macos")]
        let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
        #[cfg(not(target_os = "macos"))]
        let _ = app;
        w.show()?;
        // Windows 的 restore 也会取消最大化，只在确实最小化时恢复。
        if w.is_minimized()? {
            w.unminimize()?;
        }
        w.set_focus()
    }
}

/// 把一扇小窗调成网页量出来的那么大（更新窗口、连接选择）。
///
/// **窗口有多高，不等于网页有多高。**Tauri 在 macOS 上建的是一扇
/// `FullSizeContentView` 的窗：内容视图铺满整扇窗户，标题栏盖在它上面，
/// webview 只摆在标题栏底下那一块。而 `set_size` 说的是整扇窗户
/// （`inner_size()` 和 `outer_size()` 在这里报的也是同一个数，所以标题栏
/// 有多高，从它们之间也减不出来）—— 照着网页量出来的高度设下去，网页拿到
/// 的就少了一条标题栏，内容的最后一截被窗口下沿切掉：底部留白没了，那排
/// 按钮只剩上半截。
///
/// 标题栏多高不写死 —— 各版本不一样（Tahoe 上是 32 点），没有标题栏的窗
/// 是 0。`contentLayoutRect` 给的正是没被标题栏盖住的那一块，和整扇窗户
/// 一减就是要补上的数。
///
/// **宽高是 CSS 像素**（`width` 是 100% 时的宽度，`height` 是网页量出来的），按界面
/// 大小（见 `zoom`）换成窗口的点：两扇小窗跟着主窗口一起缩放，150% 时 CSS 的 1px 是
/// 1.5 个点。标题栏是系统画的，不跟着缩放，所以只乘网页那一块
pub(crate) fn fit(window: &tauri::Window, width: f64, height: f64) -> tauri::Result<()> {
    let z = crate::zoom::current().factor();
    let (width, height) = (width * z, height * z);
    #[cfg(target_os = "macos")]
    {
        let w = window.clone();
        // **走 Tauri 的主线程队列，不走 GCD。**紧跟在这之后网页会把窗口
        // 亮出来，那一步排在同一条队列上；换一条队列，用户就会先看见一扇
        // 大小还没调好的窗
        window.run_on_main_thread(move || {
            let Ok(ptr) = w.ns_window() else { return };
            // SAFETY: `ns_window()` 给的是这扇窗的 NSWindow，这里在主线程上
            let ns = unsafe { &*ptr.cast::<objc2_app_kit::NSWindow>() };
            let titlebar = ns.frame().size.height - ns.contentLayoutRect().size.height;
            ns.setContentSize(objc2_foundation::NSSize::new(width, height + titlebar));
        })
    }
    #[cfg(not(target_os = "macos"))]
    window.set_size(tauri::LogicalSize::new(width, height))
}

/// 没有窗口时退回菜单栏应用：不占 Dock、不进 ⌘Tab。
#[cfg(target_os = "macos")]
pub(crate) fn become_accessory(app: &tauri::AppHandle) {
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
}
