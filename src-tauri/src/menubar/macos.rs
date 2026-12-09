//! 菜单栏在 macOS 上的样子：应用自己持有的 `NSStatusItem` 和原生 `NSMenu`。
//!
//! **不用 Tauri 的托盘。**它的菜单只有文字、勾选和子菜单，画不出额度条；而且只能
//! 整份替换，替换会把开着的菜单收起来。它还在按钮上盖了一层自己的视图，按它自己
//! 记的菜单决定弹不弹 —— 换成我们的 `NSMenu` 就被那层挡住了。
//!
//! **不依赖 Tauri。**这里只认模型（[`super::model`]）和两个回调：点了什么、菜单开
//! 没开。所以它能被一个单独的小程序原样拿去挂一份假数据看样子
//! （`examples/menubar_preview.rs`），不必起整个应用。
//!
//! 所有 AppKit 调用都在主线程上。别处要改它，用 [`on_main`] 投递 —— 那走的是 GCD
//! 的主队列：菜单展开时主线程处在事件跟踪模式，别的投递方式要等菜单关了才执行。
//!
//! 菜单里自己画的那几行（「今日」那一块、额度条……）在 `info`；只给预览程序用的几样
//! （离屏画图、点开收起菜单）在 `preview`，只在开发构建里。

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSAlertStyle,
    NSAppearanceCustomization, NSApplication, NSAttributedStringNSStringDrawing, NSBezierPath,
    NSColor, NSCompositingOperation, NSControlStateValueOff, NSControlStateValueOn, NSEvent,
    NSEventMask, NSEventModifierFlags, NSFont, NSFontAttributeName, NSFontWeightMedium,
    NSFontWeightRegular, NSFontWeightSemibold, NSForegroundColorAttributeName, NSGradient,
    NSGraphicsContext, NSImage, NSImageSymbolConfiguration, NSLineCapStyle, NSLineJoinStyle,
    NSMenu, NSMenuDelegate, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
    NSWorkspace,
};
use objc2_foundation::{
    NSArray, NSAttributedString, NSDictionary, NSNumber, NSObject, NSObjectProtocol, NSPoint,
    NSRect, NSSize, NSString,
};
use objc2_quartz_core::{
    CAAnimationGroup, CABasicAnimation, CACurrentMediaTime, CALayer, CAMediaTiming,
    CAMediaTimingFunction, CATransaction, kCAMediaTimingFunctionEaseInEaseOut,
};

use super::model::{Action, Bar, Row, Style, SubItem};

mod info;
#[cfg(debug_assertions)]
pub mod preview;

use info::InfoView;

/// 菜单至少这么宽。自定义的几行按它画，标准的菜单项跟着撑满；「今日」那一块放不下时
/// 把菜单撑宽一点（见 `info::row_width`）
const MENU_WIDTH: f64 = 308.0;
/// 自定义行的左右留白：和标准菜单项的图标列对齐
const PAD: f64 = 14.0;
/// 标准菜单项的文字从这里开始（图标列之后）
const TEXT_X: f64 = 38.0;

/// 投递到主线程执行。**菜单开着时也会执行**（见模块说明）
pub fn on_main(f: impl FnOnce(MainThreadMarker) + Send + 'static) {
    dispatch2::DispatchQueue::main().exec_async(move || {
        let mtm = MainThreadMarker::new().expect("主队列就在主线程上");
        f(mtm);
    });
}

type OnAction = Rc<dyn Fn(Action)>;
type OnOpen = Rc<dyn Fn(bool)>;

struct Ui {
    /// 菜单栏上的那一项。**设成不显示时整个拿掉**（`removeStatusItem`），换回来时再建一个、
    /// 挂上同一份菜单。不用 `setVisible(false)`：它按 autosaveName 记进系统的偏好里，下次
    /// 启动这一项先是藏着的 —— 换回不认识「不显示」的旧版本，它就再也出不来了
    item: Option<Retained<NSStatusItem>>,
    menu: Retained<NSMenu>,
    target: Retained<Target>,
    /// 现在菜单里每一行的样子。样子没变就就地改，变了才重建
    shapes: Vec<String>,
    /// 和 `shapes` 一一对应的菜单项
    items: Vec<Retained<NSMenuItem>>,
    /// 这些菜单项现在画的是哪一份模型。就地改的时候拿它比：没变的（图标、子菜单的样子）不动
    rows: Vec<Row>,
    /// 按菜单项的 tag 找到它做什么
    actions: Vec<Action>,
    bar: Option<Bar>,
    /// 挂着的遮罩（流光或者圆点呼吸，见 [`glow`]）。没挂是 None
    glow: Option<Glow>,
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
    /// **回调单独放。**回调里可能弹一个模态的确认框，模态期间主线程照样处理投递
    /// 过来的更新 —— 这时要是还借着 `UI`，那次更新就会撞上
    static ON_ACTION: RefCell<Option<OnAction>> = const { RefCell::new(None) };
    static ON_OPEN: RefCell<Option<OnOpen>> = const { RefCell::new(None) };
    static OPEN: Cell<bool> = const { Cell::new(false) };
}

/// 备好菜单和回调。只调一次。**菜单栏上的那一项在第一次 [`apply`] 时才挂出来**：
/// 设成不显示的，启动时一帧都不出现
pub fn install(
    mtm: MainThreadMarker,
    on_action: impl Fn(Action) + 'static,
    on_open: impl Fn(bool) + 'static,
) {
    ON_ACTION.with(|a| *a.borrow_mut() = Some(Rc::new(on_action)));
    ON_OPEN.with(|o| *o.borrow_mut() = Some(Rc::new(on_open)));

    let target = Target::new(mtm);
    let menu = NSMenu::new(mtm);
    menu.setMinimumWidth(MENU_WIDTH);
    menu.setAutoenablesItems(false);
    menu.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    UI.with(|ui| {
        *ui.borrow_mut() = Some(Ui {
            item: None,
            menu,
            target,
            shapes: Vec::new(),
            items: Vec::new(),
            rows: Vec::new(),
            actions: Vec::new(),
            bar: None,
            glow: None,
        });
    });
}

/// 照着模型画一遍。**没变的不动**：菜单栏那一块文字和颜色都没变就不重画，菜单行的
/// 样子没变就只改文字。设成不显示的，拿掉菜单栏上的那一项（[`hide`]）
pub fn apply(mtm: MainThreadMarker, bar: &Bar, rows: &[Row]) {
    if bar.style == Style::Hidden {
        hide(mtm);
        return;
    }
    UI.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(ui) = guard.as_mut() else { return };
        let item = ui.item.get_or_insert_with(|| status_item(&ui.menu));
        if ui.bar.as_ref() != Some(bar) {
            draw_bar(mtm, item, bar);
            ui.bar = Some(bar.clone());
        }
        glow(mtm, ui);
        let shapes: Vec<String> = rows.iter().map(Row::shape).collect();
        if shapes == ui.shapes {
            refresh(mtm, ui, rows);
        } else {
            rebuild(mtm, ui, rows);
            tracing::debug!(rows = ?shapes, "菜单重建");
            ui.shapes = shapes;
        }
    });
}

/// 拿掉菜单栏上的那一项（设置里选了不显示）。**菜单留着**：换回来时挂到新建的那一项上，
/// 菜单行照旧就地改。已经拿掉了就什么都不做
pub fn hide(mtm: MainThreadMarker) {
    UI.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(ui) = guard.as_mut() else { return };
        let Some(item) = ui.item.take() else { return };
        // 菜单开着的话先收起来，不留一份挂在空处的菜单
        if OPEN.with(Cell::get) {
            ui.menu.cancelTrackingWithoutAnimation();
        }
        NSStatusBar::systemStatusBar().removeStatusItem(&item);
        glow(mtm, ui);
        // 再挂出来的是新的一项，那一块要整个重画
        ui.bar = None;
    });
}

/// 挂一项到菜单栏上，点开是 `menu`
fn status_item(menu: &NSMenu) -> Retained<NSStatusItem> {
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    // 用户按住 ⌘ 拖过的位置，下次启动、下次挂出来都还在
    item.setAutosaveName(Some(&NSString::from_str("ThinkWatchLite")));
    item.setMenu(Some(menu));
    item
}

// ------------------------------------------------------------------ 菜单栏那一块

/// 菜单栏那一块的高度。**按系统给的厚度画**，不写死
fn thickness() -> f64 {
    NSStatusBar::systemStatusBar().thickness()
}

fn draw_bar(mtm: MainThreadMarker, item: &NSStatusItem, bar: &Bar) {
    let Some(button) = item.button(mtm) else {
        return;
    };
    let image = bar_image(bar, None);
    button.setImage(Some(&image));
    button.setToolTip(Some(&NSString::from_str(&bar.tooltip)));
    let label = NSString::from_str(&bar.tooltip);
    // 旁白读的就是悬停提示那一句
    let _: () = unsafe { msg_send![&*button, setAccessibilityLabel: &*label] };
}

/// 流光走一圈多久：[`SWEEP`] 秒扫过去，剩下的时间停在暗处，再从左边进来
const GLOW_CYCLE: f64 = 1.8;
const SWEEP: f64 = 1.3;

/// 圆点呼吸：[`BREATHE`] 秒从全亮渐暗到 [`BREATHE_LOW`]，再同样慢慢亮回来
const BREATHE: f64 = 1.0;
const BREATHE_LOW: f32 = 0.25;

/// 有请求在跑时菜单栏那一块怎么动：有标识就是标识上走流光，只显示数字时是数字
/// 左边的圆点呼吸
#[derive(Clone, Copy, PartialEq)]
enum Motion {
    Sweep,
    Breathe,
}

/// 菜单栏上现在挂着的遮罩，和它是照什么搭的（哪一种动法；按钮宽高、动的那一段的左右）
struct Glow {
    motion: Motion,
    key: [f64; 4],
}

thread_local! {
    /// 流光、呼吸从哪一刻起算（Core Animation 的时钟）。遮罩换了尺寸重搭时接着这一刻
    /// 走，不从头来
    static GLOW_EPOCH: f64 = CACurrentMediaTime();
}

/// 菜单开着、关上时调：开着时流光停下（见 [`glow`]）
fn sync_glow(mtm: MainThreadMarker) {
    UI.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return;
        };
        if let Some(ui) = guard.as_mut() {
            glow(mtm, ui);
        }
    });
}

/// 有请求在跑时给菜单栏按钮的图层挂上遮罩，没有了就摘掉。**流光只走在标识上**：
/// 只显示数字时不走流光，数字左边画一个圆点（见 [`bar_image`]），遮罩让它呼吸。
/// **动画交给 Core Animation**，在系统的渲染进程里走：每帧重画按钮的话（换图或者
/// 标脏），图层重新显示、和系统的菜单栏场景同步一回，一秒二十帧就占好几个百分点的
/// CPU；挂一次遮罩之后这边什么都不用做。
///
/// **菜单开着时摘掉**：旧系统上菜单栏的高亮底色是按钮自己画的，遮罩会把它也压暗。
/// 系统设了减弱动态效果就不动：亮带停在正中间，圆点常亮
fn glow(mtm: MainThreadMarker, ui: &mut Ui) {
    let Some(button) = ui.item.as_ref().and_then(|item| item.button(mtm)) else {
        ui.glow = None;
        return;
    };
    let want = ui
        .bar
        .as_ref()
        .filter(|b| b.busy && !OPEN.with(Cell::get))
        .map(|b| {
            if b.style == Style::Numbers {
                Motion::Breathe
            } else {
                Motion::Sweep
            }
        });
    let layer = {
        button.setWantsLayer(true);
        button.layer()
    };
    let Some(layer) = layer else { return };
    let Some(motion) = want else {
        if ui.glow.take().is_some() {
            unsafe { layer.setMask(None) };
        }
        return;
    };
    let bounds = button.bounds();
    let image = match (button.cell(), button.image()) {
        (Some(cell), Some(_)) => cell.imageRectForBounds(bounds),
        _ => return,
    };
    // 圆点那一段左右各多留 1pt，抗锯齿的边也跟着呼吸；右边离数字还有 1pt
    let (x0, x1) = match motion {
        Motion::Sweep => (EDGE, EDGE + MARK_W),
        Motion::Breathe => (EDGE - 1.0, EDGE + DOT + 1.0),
    };
    let key = [
        bounds.size.width,
        bounds.size.height,
        image.origin.x + x0,
        image.origin.x + x1,
    ];
    if ui
        .glow
        .as_ref()
        .is_some_and(|g| g.motion == motion && g.key == key)
    {
        return;
    }
    let mask = match motion {
        Motion::Sweep => glow_mask(bounds, key[2], key[3]),
        Motion::Breathe => breathe_mask(bounds, key[2], key[3]),
    };
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    // 新建的图层，没有父图层，也不是别的图层的遮罩
    unsafe { layer.setMask(Some(&mask)) };
    CATransaction::commit();
    ui.glow = Some(Glow { motion, key });
}

/// 遮罩的底子：`x0..x1` 以外原样（不透明），返回整个遮罩和中间那一段，那一段怎么动
/// 由调用方往上挂
fn mask_around(bounds: NSRect, x0: f64, x1: f64) -> (Retained<CALayer>, Retained<CALayer>) {
    let h = bounds.size.height;
    let mask = CALayer::layer();
    mask.setFrame(bounds);
    let opaque = NSColor::blackColor().CGColor();
    for (x, w) in [(0.0, x0), (x1, bounds.size.width - x1)] {
        let side = CALayer::layer();
        side.setFrame(rect(x, 0.0, w.max(0.0), h));
        side.setBackgroundColor(Some(&opaque));
        mask.addSublayer(&side);
    }
    let track = CALayer::layer();
    track.setFrame(rect(x0, 0.0, x1 - x0, h));
    mask.addSublayer(&track);
    (mask, track)
}

/// 圆点呼吸的遮罩：`x0..x1` 那一段的透明度在 1 和 [`BREATHE_LOW`] 之间缓进缓出地来回
fn breathe_mask(bounds: NSRect, x0: f64, x1: f64) -> Retained<CALayer> {
    let (mask, track) = mask_around(bounds, x0, x1);
    track.setBackgroundColor(Some(&NSColor::blackColor().CGColor()));
    if !NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion() {
        let fade = CABasicAnimation::animationWithKeyPath(Some(&NSString::from_str("opacity")));
        let from = NSNumber::new_f32(1.0);
        let to = NSNumber::new_f32(BREATHE_LOW);
        unsafe {
            fade.setFromValue(Some(&from));
            fade.setToValue(Some(&to));
            fade.setTimingFunction(Some(&CAMediaTimingFunction::functionWithName(
                kCAMediaTimingFunctionEaseInEaseOut,
            )));
        }
        fade.setDuration(BREATHE);
        fade.setAutoreverses(true);
        fade.setRepeatCount(f32::INFINITY);
        fade.setBeginTime(GLOW_EPOCH.with(|t| *t));
        track.addAnimation_forKey(&fade, Some(&NSString::from_str("breathe")));
    }
    mask
}

/// 流光遮罩：`x0..x1` 那一段压到 [`GLOW_BASE`]、上面一条亮带来回扫，别处原样（不透明）
fn glow_mask(bounds: NSRect, x0: f64, x1: f64) -> Retained<CALayer> {
    let h = bounds.size.height;
    let (mask, track) = mask_around(bounds, x0, x1);
    track.setMasksToBounds(true);
    track.setBackgroundColor(Some(
        &NSColor::colorWithWhite_alpha(0.0, GLOW_BASE).CGColor(),
    ));
    let band = CALayer::layer();
    band.setFrame(rect(-2.0 * GLOW_HALF, 0.0, 2.0 * GLOW_HALF, h));
    let image = band_image();
    let contents: &AnyObject = &image;
    unsafe { band.setContents(Some(contents)) };
    if NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion() {
        band.setPosition(NSPoint::new((x1 - x0) / 2.0, h / 2.0));
    } else {
        // 模型上的位置在左边外面：一趟扫完、停在暗处的那一段，亮带就在那儿
        let sweep = CABasicAnimation::animationWithKeyPath(Some(&NSString::from_str("position.x")));
        let from = NSNumber::new_f64(-GLOW_HALF);
        let to = NSNumber::new_f64(x1 - x0 + GLOW_HALF);
        unsafe {
            sweep.setFromValue(Some(&from));
            sweep.setToValue(Some(&to));
        }
        sweep.setDuration(SWEEP);
        let cycle = CAAnimationGroup::animation();
        cycle.setAnimations(Some(&NSArray::from_retained_slice(&[
            Retained::into_super(Retained::into_super(sweep)),
        ])));
        cycle.setDuration(GLOW_CYCLE);
        cycle.setRepeatCount(f32::INFINITY);
        cycle.setBeginTime(GLOW_EPOCH.with(|t| *t));
        band.addAnimation_forKey(&cycle, Some(&NSString::from_str("glow")));
    }
    track.addSublayer(&band);
    mask
}

/// 亮带：中间不透明、两边透明，余弦过渡。拉伸着贴在遮罩里，横向的过渡不怕缩放
fn band_image() -> Retained<NSImage> {
    let block = RcBlock::new(|r: NSRect| -> Bool {
        let stops: Vec<Retained<NSColor>> = (0..=24)
            .map(|i| {
                let d = (i as f64 / 12.0 - 1.0).abs();
                NSColor::colorWithWhite_alpha(0.0, lift(d))
            })
            .collect();
        if let Some(g) =
            NSGradient::initWithColors(NSGradient::alloc(), &NSArray::from_retained_slice(&stops))
        {
            g.drawInRect_angle(r, 0.0);
        }
        Bool::YES
    });
    NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(2.0 * GLOW_HALF, 4.0), false, &block)
}

/// 离亮带中心 `d`（以半宽为 1）处亮多少：中心 1，到半宽处落到 0
fn lift(d: f64) -> f64 {
    (1.0 + (d.min(1.0) * std::f64::consts::PI).cos()) / 2.0
}

/// 标识的尺寸：高 15pt，按应用图标 32 格坐标里 TW 字形所在的 22×20 那一块取宽
const MARK_H: f64 = 15.0;
const MARK_W: f64 = MARK_H * 22.0 / 20.0;
const GAP: f64 = 5.0;
const EDGE: f64 = 3.0;
/// 只显示数字时有请求在跑，数字左边的圆点：直径，和离数字多远
const DOT: f64 = 5.0;
const DOT_GAP: f64 = 2.0;

/// 画成一张图。**正常时是模板图**：系统按菜单栏的深浅自动着色；网关不在的时候要
/// 画红色角标，只能关掉模板，用跟着外观走的系统颜色自己画。**额度不改这一块的颜色**
/// （见 `Tone`）：紧张、用完都在菜单里的那一行说。
///
/// 有请求在跑时标识上走流光：整个标识压暗，一条亮带从左往右扫过。**数字上不走**：
/// 只显示数字时在数字左边画一个圆点。菜单栏上的流光和圆点的呼吸是图层遮罩
/// （见 [`glow`]），图本身照常画，`phase` 给 None；预览和截图没有图层，给 `phase`
/// （扫到哪儿，0 刚进来、1 刚出去）就把流光的那一帧画进图里，圆点照常全亮
pub fn bar_image(bar: &Bar, phase: Option<f64>) -> Retained<NSImage> {
    let show_mark = bar.style != Style::Numbers;
    let show_numbers = bar.style != Style::Icon;
    let (top, bottom) = bar
        .numbers
        .clone()
        .unwrap_or_else(|| ("—".to_string(), "—".to_string()));
    // 和菜单栏上别的数字（网速、电量这些）一样 9pt，两行一样。用中等字重：模板图被系统
    // 着成约 85% 的黑，常规字重比别家画纯黑的读数显得淡
    let font = mono(9.0, weight(Weight::Medium));
    let (top_font, bottom_font) = (font.clone(), font);
    let numbers_w = if show_numbers {
        let a = attributed(&top, &top_font, &NSColor::labelColor())
            .size()
            .width;
        let b = attributed(&bottom, &bottom_font, &NSColor::labelColor())
            .size()
            .width;
        a.max(b).ceil()
    } else {
        0.0
    };
    let dot_w = if !show_mark && bar.busy {
        DOT + DOT_GAP
    } else {
        0.0
    };
    let mut width = EDGE * 2.0 + dot_w + numbers_w;
    if show_mark {
        width += MARK_W;
    }
    if show_mark && show_numbers {
        width += GAP;
    }
    let height = thickness();
    let template = !bar.alert;
    let glow = phase.filter(|_| show_mark && bar.busy);
    let bar = bar.clone();
    let block = RcBlock::new(move |_rect: NSRect| -> Bool {
        let fg = if template {
            NSColor::blackColor()
        } else {
            NSColor::labelColor()
        };
        let alpha = if bar.dim { 0.42 } else { 1.0 };
        let mut x = EDGE;
        if show_mark {
            draw_mark(
                x,
                (height - MARK_H) / 2.0,
                &fg.colorWithAlphaComponent(alpha),
            );
            if bar.alert {
                fill_oval(
                    x + MARK_W - 2.0,
                    (height - MARK_H) / 2.0 - 2.5,
                    7.0,
                    &NSColor::systemRedColor(),
                );
            }
            x += MARK_W + GAP;
        }
        if show_numbers {
            // 仅数值时没有角标可画：不在运行就让破折号本身变红，而且不淡化
            let (color, alpha) = if bar.alert && !show_mark {
                (NSColor::systemRedColor(), 1.0)
            } else {
                (fg.clone(), alpha)
            };
            let color = color.colorWithAlphaComponent(alpha);
            if dot_w > 0.0 {
                fill_oval(x, (height - DOT) / 2.0, DOT, &color);
                x += dot_w;
            }
            // 两行都右对齐：数字变长时向左伸，右边缘不动
            let a = attributed(&top, &top_font, &color);
            let b = attributed(&bottom, &bottom_font, &color);
            let right = x + numbers_w;
            let line = 9.5;
            let y0 = (height - line * 2.0) / 2.0 - 0.5;
            a.drawAtPoint(NSPoint::new(right - a.size().width, y0));
            b.drawAtPoint(NSPoint::new(right - b.size().width, y0 + line));
        }
        if let Some(phase) = glow {
            glow_paint(EDGE, EDGE + MARK_W, height, phase);
        }
        Bool::YES
    });
    let image =
        NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(width, height), true, &block);
    image.setTemplate(template);
    image
}

/// 应用图标里的 TW 字形：T 的横、T 的竖（同时是 W 的轴）、W。圆头圆角
fn draw_mark(x: f64, y: f64, color: &NSColor) {
    let s = MARK_H / 20.0;
    let p = |gx: f64, gy: f64| NSPoint::new(x + (gx - 5.0) * s, y + (gy - 7.0) * s);
    let path = NSBezierPath::new();
    path.moveToPoint(p(7.0, 9.0));
    path.lineToPoint(p(25.0, 9.0));
    path.moveToPoint(p(16.0, 9.0));
    path.lineToPoint(p(16.0, 17.0));
    path.moveToPoint(p(7.0, 17.0));
    path.lineToPoint(p(11.5, 25.0));
    path.lineToPoint(p(16.0, 17.0));
    path.lineToPoint(p(20.5, 25.0));
    path.lineToPoint(p(25.0, 17.0));
    path.setLineWidth(2.1);
    path.setLineCapStyle(NSLineCapStyle::Round);
    path.setLineJoinStyle(NSLineJoinStyle::Round);
    color.setStroke();
    path.stroke();
}

/// 流光：暗处的透明度，和亮带的半宽（pt）
const GLOW_BASE: f64 = 0.4;
const GLOW_HALF: f64 = 6.0;

/// 把图里 `x0..x1` 这一段已经画好的东西按流光的那一帧裁一遍透明度（DestinationIn）：
/// 和菜单栏上的遮罩（[`glow_mask`]）同一个样子，给预览和截图用。**模板图只认透明度**，
/// 系统按菜单栏深浅着色，所以「亮」就是不透明：深色菜单栏上是一条白光，浅色上是一条黑影
fn glow_paint(x0: f64, x1: f64, height: f64, phase: f64) {
    let Some(ctx) = NSGraphicsContext::currentContext() else {
        return;
    };
    let (start, end) = (x0.floor(), x1.ceil());
    let center = start - GLOW_HALF + (end - start + 2.0 * GLOW_HALF) * phase;
    let steps = ((end - start) * 4.0) as usize;
    let stops: Vec<Retained<NSColor>> = (0..=steps)
        .map(|i| {
            let x = start + (end - start) * i as f64 / steps as f64;
            let d = (x - center).abs() / GLOW_HALF;
            NSColor::colorWithWhite_alpha(0.0, GLOW_BASE + (1.0 - GLOW_BASE) * lift(d))
        })
        .collect();
    let Some(gradient) =
        NSGradient::initWithColors(NSGradient::alloc(), &NSArray::from_retained_slice(&stops))
    else {
        return;
    };
    ctx.setCompositingOperation(NSCompositingOperation::DestinationIn);
    gradient.drawInRect_angle(rect(start, 0.0, end - start, height), 0.0);
    ctx.setCompositingOperation(NSCompositingOperation::SourceOver);
}

fn fill_oval(x: f64, y: f64, d: f64, color: &NSColor) {
    color.setFill();
    NSBezierPath::bezierPathWithOvalInRect(rect(x, y, d, d)).fill();
}

// ------------------------------------------------------------------ 菜单

fn rebuild(mtm: MainThreadMarker, ui: &mut Ui, rows: &[Row]) {
    ui.menu.removeAllItems();
    ui.items.clear();
    ui.actions.clear();
    for row in rows {
        let item = make_item(mtm, ui, row);
        ui.menu.addItem(&item);
        ui.items.push(item);
    }
    ui.rows = rows.to_vec();
}

/// 样子没变：只换文字和数据。**不删不加**，开着的菜单不跳 —— 子菜单里的项也一样
fn refresh(mtm: MainThreadMarker, ui: &mut Ui, rows: &[Row]) {
    ui.actions.clear();
    let drawn = std::mem::take(&mut ui.rows);
    for (n, (row, item)) in rows.iter().zip(ui.items.clone()).enumerate() {
        match row {
            Row::Separator => {}
            Row::Item(i) => {
                let was = match drawn.get(n) {
                    Some(Row::Item(was)) => Some(was),
                    _ => None,
                };
                fill_item(mtm, ui, &item, i, was);
            }
            _ => {
                let tag = row_action(row).map(|a| push_action(ui, a.clone()));
                set_tooltip(&item, row);
                if let Some(view) = item.view().and_then(|v| v.downcast::<InfoView>().ok()) {
                    view.set_row(row.clone(), tag);
                }
            }
        }
    }
    ui.rows = rows.to_vec();
}

fn row_action(row: &Row) -> Option<&Action> {
    match row {
        Row::Today(d) => Some(&d.action),
        Row::Section {
            action: Some(action),
            ..
        } => Some(action),
        Row::Notice { action, .. } | Row::Quota { action, .. } | Row::Live { action, .. } => {
            Some(action)
        }
        _ => None,
    }
}

/// 自画的那几行的悬停提示：「今日」那一块的大字是取整过的，准数和那一行放不下的小字在这里
fn set_tooltip(item: &NSMenuItem, row: &Row) {
    let tip = match row {
        Row::Today(d) => d.tooltip.as_deref().map(NSString::from_str),
        _ => None,
    };
    item.setToolTip(tip.as_deref());
    // 自画的那一行盖在菜单项上面，鼠标停在它身上：它自己也带一份
    if let Some(view) = item.view() {
        view.setToolTip(tip.as_deref());
    }
}

fn push_action(ui: &mut Ui, action: Action) -> isize {
    ui.actions.push(action);
    (ui.actions.len() - 1) as isize
}

fn make_item(mtm: MainThreadMarker, ui: &mut Ui, row: &Row) -> Retained<NSMenuItem> {
    match row {
        Row::Separator => NSMenuItem::separatorItem(mtm),
        Row::Item(i) => {
            let item = NSMenuItem::new(mtm);
            fill_item(mtm, ui, &item, i, None);
            item
        }
        _ => {
            let item = NSMenuItem::new(mtm);
            let tag = row_action(row).map(|a| push_action(ui, a.clone()));
            let view = InfoView::new(mtm, row.clone(), tag);
            item.setView(Some(&view));
            set_tooltip(&item, row);
            item
        }
    }
}

/// 按模型填一个标准菜单项。`was` 是它现在画着的那一份（就地改时才有）：和它一样的部分
/// 不再动
fn fill_item(
    mtm: MainThreadMarker,
    ui: &mut Ui,
    item: &NSMenuItem,
    i: &super::model::Item,
    was: Option<&super::model::Item>,
) {
    item.setAttributedTitle(Some(&item_title(&i.title, i.right.as_deref())));
    item.setEnabled(i.enabled);
    // **图标变了才换**：菜单开着时每秒填一遍，每一遍都去取一次 SF Symbol 再设回去，是主线程
    // 上的白功夫
    if was.is_none_or(|w| (w.icon, w.accent) != (i.icon, i.accent)) {
        if let Some(icon) = i.icon.filter(|s| !s.is_empty()) {
            item.setImage(
                symbol(icon, i.accent.then(NSColor::controlAccentColor).as_deref()).as_deref(),
            );
        } else {
            item.setImage(None);
        }
    }
    // **变了才设**，没有了要清掉（呼出快捷键在设置里关掉、换掉时）
    if was.is_none_or(|w| w.key != i.key) {
        let (equivalent, mask) = match &i.key {
            Some(k) => {
                let mut mask = NSEventModifierFlags::empty();
                for (on, flag) in [
                    (k.control, NSEventModifierFlags::Control),
                    (k.option, NSEventModifierFlags::Option),
                    (k.shift, NSEventModifierFlags::Shift),
                    (k.command, NSEventModifierFlags::Command),
                ] {
                    if on {
                        mask |= flag;
                    }
                }
                (k.equivalent.as_str(), mask)
            }
            None => ("", NSEventModifierFlags::empty()),
        };
        item.setKeyEquivalent(&NSString::from_str(equivalent));
        item.setKeyEquivalentModifierMask(mask);
    }
    let target_obj = ui.target.clone();
    let target: &AnyObject = &target_obj;
    match &i.action {
        Some(a) => {
            let tag = push_action(ui, a.clone());
            item.setTag(tag);
            unsafe {
                item.setTarget(Some(target));
                item.setAction(Some(sel!(pick:)));
            }
        }
        None => unsafe {
            item.setAction(None);
        },
    }
    if i.submenu.is_empty() {
        item.setSubmenu(None);
        return;
    }
    // 子菜单的样子没变（一样多的项，线隔在一样的地方）：**就地改**每一项的字、勾和动作。
    // 整份删了再加的话，开着的子菜单每秒跳一下，鼠标停着的那一项也跟着没了
    if let Some(sub) = item.submenu()
        && was.is_some_and(|w| same_layout(&w.submenu, &i.submenu))
        && sub.numberOfItems() == layout_len(&i.submenu)
    {
        let mut at = 0;
        for m in &i.submenu {
            at += isize::from(m.sep_before);
            if let Some(one) = sub.itemAtIndex(at) {
                fill_sub(ui, &one, m, target);
            }
            at += 1;
        }
        return;
    }
    let sub = match item.submenu() {
        Some(s) => {
            s.removeAllItems();
            s
        }
        None => {
            let s = NSMenu::new(mtm);
            s.setAutoenablesItems(false);
            item.setSubmenu(Some(&s));
            s
        }
    };
    for m in &i.submenu {
        if m.sep_before {
            sub.addItem(&NSMenuItem::separatorItem(mtm));
        }
        let one = NSMenuItem::new(mtm);
        fill_sub(ui, &one, m, target);
        sub.addItem(&one);
    }
}

/// 子菜单里的一项：字、勾、点了做什么
fn fill_sub(ui: &mut Ui, one: &NSMenuItem, m: &SubItem, target: &AnyObject) {
    one.setTitle(&NSString::from_str(&m.title));
    one.setState(if m.checked {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    });
    one.setTag(push_action(ui, m.action.clone()));
    unsafe {
        one.setTarget(Some(target));
        one.setAction(Some(sel!(pick:)));
    }
}

/// 两份子菜单的样子一样：一样多的项，线隔在一样的地方
fn same_layout(a: &[SubItem], b: &[SubItem]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.sep_before == y.sep_before)
}

/// 子菜单里一共有几项：每一项，再加上隔在它前面的线
fn layout_len(items: &[SubItem]) -> isize {
    items.iter().map(|m| 1 + isize::from(m.sep_before)).sum()
}

/// 标题，右边跟一段淡色的字（时刻、当前选中的成员）。**用系统的语义颜色**：菜单项
/// 高亮时它们自己换成高亮的那一套
fn item_title(title: &str, right: Option<&str>) -> Retained<NSAttributedString> {
    let font = NSFont::menuFontOfSize(0.0);
    let mut out = attributed(title, &font, &NSColor::labelColor());
    if let Some(right) = right {
        let s = objc2_foundation::NSMutableAttributedString::initWithAttributedString(
            objc2_foundation::NSMutableAttributedString::alloc(),
            &out,
        );
        let gap = attributed("    ", &font, &NSColor::labelColor());
        s.appendAttributedString(&gap);
        s.appendAttributedString(&attributed(right, &font, &NSColor::secondaryLabelColor()));
        out = Retained::into_super(s);
    }
    out
}

/// SF Symbol。`color` 给了就按它上色（有新版本时的强调色），否则是模板图，跟菜单一起变色
fn symbol(name: &str, color: Option<&NSColor>) -> Option<Retained<NSImage>> {
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        None,
    )?;
    match color {
        Some(c) => {
            let config = NSImageSymbolConfiguration::configurationWithHierarchicalColor(c);
            let tinted = image.imageWithSymbolConfiguration(&config)?;
            tinted.setTemplate(false);
            Some(tinted)
        }
        None => {
            image.setTemplate(true);
            Some(image)
        }
    }
}

// ------------------------------------------------------------------ 点击与开合

define_class!(
    /// 菜单项的 target，也是菜单的 delegate
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ThinkWatchMenuTarget"]
    struct Target;

    impl Target {
        #[unsafe(method(pick:))]
        fn pick(&self, sender: &NSMenuItem) {
            dispatch(sender.tag());
        }
    }

    unsafe impl NSObjectProtocol for Target {}

    unsafe impl NSMenuDelegate for Target {
        #[unsafe(method(menuWillOpen:))]
        fn menu_will_open(&self, menu: &NSMenu) {
            // **菜单跟应用内选的外观走**（跟随系统时就是系统的深浅模式），不跟菜单栏
            // —— macOS 26 的菜单栏透明，深浅随壁纸变：深色模式配亮壁纸时它是浅的。
            // 显式设上，不留给 AppKit 去推断状态栏菜单该继承谁
            let mtm = MainThreadMarker::from(self);
            menu.setAppearance(Some(&NSApplication::sharedApplication(mtm).effectiveAppearance()));
            OPEN.with(|o| o.set(true));
            sync_glow(mtm);
            if let Some(f) = ON_OPEN.with(|o| o.borrow().clone()) {
                f(true);
            }
        }

        #[unsafe(method(menuDidClose:))]
        fn menu_did_close(&self, _menu: &NSMenu) {
            OPEN.with(|o| o.set(false));
            sync_glow(MainThreadMarker::from(self));
            if let Some(f) = ON_OPEN.with(|o| o.borrow().clone()) {
                f(false);
            }
        }
    }
);

impl Target {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

/// 按 tag 找到要做的事，**放开 `UI` 之后**再交给回调
fn dispatch(tag: isize) {
    let action = UI.with(|ui| {
        ui.borrow()
            .as_ref()
            .and_then(|ui| ui.actions.get(tag as usize).cloned())
    });
    let Some(action) = action else { return };
    // 菜单的动作在菜单收起之后才执行；再往后排一拍，让它彻底收干净，再弹确认框之类
    on_main(move |_| {
        if let Some(f) = ON_ACTION.with(|a| a.borrow().clone()) {
            f(action);
        }
    });
}

/// 退出前的确认。**原生的对话框**：不为了问一句话去拉起整个主窗口
pub fn confirm_quit(mtm: MainThreadMarker, in_flight: usize) -> bool {
    let app = NSApplication::sharedApplication(mtm);
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Warning);
    alert.setMessageText(&NSString::from_str(tr!(
        "退出 ThinkWatch Lite",
        "Quit ThinkWatch Lite",
        "ThinkWatch Lite を終了";
        "退出 ThinkWatch Lite",
        "ThinkWatch Lite 종료",
        "Salir de ThinkWatch Lite",
    )));
    let mut info = tr!(
        "退出后网关将停止监听，所有已接管的客户端将立即无法连接。",
        "After quitting, the gateway stops listening, and every connected client immediately loses its connection.",
        "終了するとゲートウェイが停止し、接続中のすべてのクライアントが切断されます。";
        "退出後閘道器將停止監聽，所有已接管的用戶端將立即無法連線。",
        "After quitting, the gateway stops listening, and every connected client immediately loses its connection.",
        "Después de dejar de fumar, la puerta de enlace deja de escuchar, y cada cliente conectado inmediatamente pierde su conexión.",
    )
    .to_string();
    if in_flight > 0 {
        info.push('\n');
        info.push_str(&tr!(
            format!("{in_flight} 个请求正在进行，将被中断。"),
            if in_flight == 1 {
                "1 request in progress will be interrupted.".to_string()
            } else {
                format!("{in_flight} requests in progress will be interrupted.")
            },
            format!("処理中のリクエスト {in_flight} 件が中断されます。");
            format!("{in_flight} 個請求正在進行，將被中斷。"),
            if in_flight == 1 {
                "1 request in progress will be interrupted.".to_string()
            } else {
                format!("{in_flight} requests in progress will be interrupted.")
            },
            if in_flight == 1 {
                "1 request in progress will be interrupted.".to_string()
            } else {
                format!("{in_flight} las solicitudes en curso serán interrumpidas.")
            },
        ));
    }
    alert.setInformativeText(&NSString::from_str(&info));
    // **取消是默认按钮**：回车不该变成一次退出。要明说 —— 标题恰好是英文「Cancel」时，
    // AppKit 给它配的是 Esc，对话框里就没有默认按钮了
    let cancel = alert.addButtonWithTitle(&NSString::from_str(tr!(
        "取消",
        "Cancel",
        "キャンセル";
        "取消",
        "취소",
        "Cancelar",
    )));
    cancel.setKeyEquivalent(&NSString::from_str("\r"));
    let quit = alert.addButtonWithTitle(&NSString::from_str(tr!(
        "退出",
        "Quit",
        "終了";
        "退出",
        "종료",
        "Salir",
    )));
    quit.setHasDestructiveAction(true);
    // Esc 也是取消。一个按钮只有一个快捷键，所以在对话框开着的这段时间里单独接住它
    let esc = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        if unsafe { event.as_ref() }.keyCode() == KEY_ESCAPE {
            NSApplication::sharedApplication(mtm).stopModalWithCode(NSAlertFirstButtonReturn);
            return std::ptr::null_mut();
        }
        event.as_ptr()
    });
    let monitor = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &esc)
    };
    let answer = alert.runModal();
    if let Some(monitor) = monitor {
        unsafe { NSEvent::removeMonitor(&monitor) };
    }
    // 只有点了「退出」才退：模态被系统收掉之类别的返回值一律当没退
    answer == NSAlertSecondButtonReturn
}

/// Esc 的键码
const KEY_ESCAPE: u16 = 53;

/// 一句话的提示框（检查更新之后「已是最新版本」这类）
pub fn inform(mtm: MainThreadMarker, title: &str, body: &str) {
    let app = NSApplication::sharedApplication(mtm);
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(body));
    alert.addButtonWithTitle(&NSString::from_str(tr!(
        "好",
        "OK";
        "好",
        "OK",
        "OK",
    )));
    alert.runModal();
}

// ------------------------------------------------------------------ 画字的小工具

#[derive(Clone, Copy)]
enum Weight {
    Regular,
    Medium,
    Semibold,
}

fn weight(w: Weight) -> f64 {
    // SAFETY: AppKit 导出的常量，只读
    unsafe {
        match w {
            Weight::Regular => NSFontWeightRegular,
            Weight::Medium => NSFontWeightMedium,
            Weight::Semibold => NSFontWeightSemibold,
        }
    }
}

fn sys(size: f64, weight: f64) -> Retained<NSFont> {
    NSFont::systemFontOfSize_weight(size, weight)
}

/// 等宽数字：同位数的数字一样宽，数字变化时右边的东西不跳
fn mono(size: f64, weight: f64) -> Retained<NSFont> {
    NSFont::monospacedDigitSystemFontOfSize_weight(size, weight)
}

fn attributed(text: &str, font: &NSFont, color: &NSColor) -> Retained<NSAttributedString> {
    // SAFETY: AppKit 导出的键，只读
    let keys = unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
    let values: [&AnyObject; 2] = [font.as_ref(), color.as_ref()];
    let attrs = NSDictionary::from_slices(&keys, &values);
    unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &NSString::from_str(text),
            Some(&attrs),
        )
    }
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}
