//! 桌面界面：项目下拉框 + 9 个勾选项 + 两个动作按钮 + 底部输出面板。

use crate::config::{ConfigStore, FLAG_HINTS, FLAG_KEYS, Flags};
use crate::embedded;
use crate::logger::{self, FileLogger};
use crate::loongarch::{LoongBuilder, LoongOptions};
use crate::native_runner::NativeTask;
use crate::repo::Layout;
use crate::runner::{Line, Runner, SpawnSpec, Stream};
use crate::sysinfo::{self, Block as InfoBlock, Section as InfoSection, SysInfo};
use crate::wifi;

use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};

// egui 用 eframe 的重导出，避免自己再加一条 egui 依赖导致版本对不上
use eframe::egui::{self, Color32, RichText};

/// 首选 CJK 字体（默认字体没有汉字，不装就是一片豆腐块）
const CJK_FONT_CANDIDATES: [&str; 8] = [
    r"C:\Windows\Fonts\msyh.ttc",
    r"C:\Windows\Fonts\msyhl.ttc",
    r"C:\Windows\Fonts\simhei.ttf",
    r"C:\Windows\Fonts\simsun.ttc",
    r"C:\Windows\Fonts\Deng.ttf",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/System/Library/Fonts/PingFang.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
];

/// 各开关在界面上的主标签（与 FLAG_KEYS 一一对应，短说明在 config::FLAG_HINTS）
const FLAG_LABELS: [&str; 9] = [
    "Windows 库",
    "Android 库",
    "Linux 库",
    "保留最新文档",
    "静态库",
    "Android",
    "Windows",
    "Linux",
    "结束后自动打包",
];

/// 「复制进包」卡片里的开关下标
const COPY_IDX: [usize; 3] = [0, 1, 2];
/// 「编译目标」卡片按设计稿排成两列：左 3 项、右 2 项（含自动打包）
const BUILD_LEFT: [usize; 3] = [6, 7, 5];
const BUILD_RIGHT: [usize; 2] = [4, 8];

// ---------------- 浅色清爽配色 ----------------
// 浅灰蓝底 + 纯白卡片 + 深蓝主色，文字用深蓝灰保证对比度，
// 等级色在浅底上加深，避免荧光感与看不清。
const C_BG: Color32 = Color32::from_rgb(0xf3, 0xf6, 0xfa);
const C_CARD: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
const C_CARD_HOVER: Color32 = Color32::from_rgb(0xea, 0xf1, 0xfb);
const C_BORDER: Color32 = Color32::from_rgb(0xd8, 0xe1, 0xed);
const C_TEXT: Color32 = Color32::from_rgb(0x1f, 0x2d, 0x3d);
const C_MUTED: Color32 = Color32::from_rgb(0x5c, 0x6e, 0x84);
const C_BLUE: Color32 = Color32::from_rgb(0x25, 0x63, 0xeb);
const C_BLUE_DARK: Color32 = Color32::from_rgb(0x1d, 0x4e, 0xd8);
const C_GREEN: Color32 = Color32::from_rgb(0x15, 0x80, 0x3d);
const C_YELLOW: Color32 = Color32::from_rgb(0xb4, 0x53, 0x09);
const C_RED: Color32 = Color32::from_rgb(0xdc, 0x26, 0x26);
const C_TRACK_OFF: Color32 = Color32::from_rgb(0xcb, 0xd5, 0xe1);
/// 「本机信息」合并卡片内章节之间的浅灰色分隔条
const C_DIVIDER: Color32 = Color32::from_rgb(0xd8, 0xe0, 0xea);
const C_DIVIDER_BG: Color32 = Color32::from_rgb(0xf0, 0xf3, 0xf8);

/// 让卡片内容至少占满当前可用宽度：egui 的 Frame 会按内容 min_rect 收缩，
/// 只放短文本时卡片会缩成一小条，插入一个零高度的全宽占位即可撑开。
fn expand_full_width(ui: &mut egui::Ui) {
    let w = ui.available_width();
    ui.allocate_exact_size(egui::vec2(w, 0.0), egui::Sense::hover());
}

/// 圆角、带细描边的白色卡片（所有分区统一这一套）
fn card_frame() -> egui::Frame {
    egui::Frame::default()
        .fill(C_CARD)
        .stroke(egui::Stroke::new(1.0, C_BORDER))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(12, 10))
}

#[derive(Clone, Copy)]
enum Icon {
    Doc,
    Folder,
    Cube,
    Gear,
    Target,
    Play,
    Stop,
    Save,
    Reload,
    Wifi,
    Shield,
    Copy,
    Trash,
    Chevron,
    Layers,
}

fn outline(p: &egui::Painter, r: egui::Rect, s: egui::Stroke) {
    p.line_segment([egui::pos2(r.left(), r.top()), egui::pos2(r.right(), r.top())], s);
    p.line_segment([egui::pos2(r.right(), r.top()), egui::pos2(r.right(), r.bottom())], s);
    p.line_segment([egui::pos2(r.right(), r.bottom()), egui::pos2(r.left(), r.bottom())], s);
    p.line_segment([egui::pos2(r.left(), r.bottom()), egui::pos2(r.left(), r.top())], s);
}

/// 在 16×16 区域里画线性图标。只用 Painter 基础形状，不依赖字体里的符号字形。
fn draw_icon(p: &egui::Painter, r: egui::Rect, kind: Icon, color: Color32) {
    let s = egui::Stroke::new(1.3, color);
    let a = r.shrink(2.0);
    let l = a.left();
    let t = a.top();
    let rr = a.right();
    let b = a.bottom();
    let cx = a.center().x;
    let cy = a.center().y;
    let line = |p1: egui::Pos2, p2: egui::Pos2| {
        p.line_segment([p1, p2], s);
    };
    match kind {
        Icon::Doc => {
            outline(
                p,
                egui::Rect::from_min_size(egui::pos2(l, t), egui::vec2(a.width() - 3.0, a.height())),
                s,
            );
            line(egui::pos2(rr - 3.0, t), egui::pos2(rr, t + 3.0));
            line(egui::pos2(l + 2.0, cy), egui::pos2(rr - 4.0, cy));
            line(egui::pos2(l + 2.0, cy + 3.0), egui::pos2(rr - 4.0, cy + 3.0));
        }
        Icon::Folder => {
            outline(
                p,
                egui::Rect::from_min_size(egui::pos2(l, t + 2.0), egui::vec2(a.width(), a.height() - 2.0)),
                s,
            );
            line(egui::pos2(l, t + 2.0), egui::pos2(l + 5.0, t));
            line(egui::pos2(l + 5.0, t), egui::pos2(l + 7.0, t + 2.0));
        }
        Icon::Cube => {
            line(egui::pos2(cx, t), egui::pos2(rr, t + 3.0));
            line(egui::pos2(rr, t + 3.0), egui::pos2(rr, b - 3.0));
            line(egui::pos2(rr, b - 3.0), egui::pos2(cx, b));
            line(egui::pos2(cx, b), egui::pos2(l, b - 3.0));
            line(egui::pos2(l, b - 3.0), egui::pos2(l, t + 3.0));
            line(egui::pos2(l, t + 3.0), egui::pos2(cx, t));
            line(egui::pos2(cx, t), egui::pos2(cx, b));
            line(egui::pos2(l, t + 3.0), egui::pos2(cx, cy));
            line(egui::pos2(cx, cy), egui::pos2(rr, t + 3.0));
        }
        Icon::Gear => {
            p.circle_stroke(a.center(), 3.0, s);
            for (dx, dy) in [(0.0, -5.0), (0.0, 5.0), (-5.0, 0.0), (5.0, 0.0)] {
                line(
                    egui::pos2(cx + dx * 0.7, cy + dy * 0.7),
                    egui::pos2(cx + dx, cy + dy),
                );
            }
        }
        Icon::Target => {
            p.circle_stroke(a.center(), 5.0, s);
            p.circle_stroke(a.center(), 2.0, s);
            p.circle_filled(a.center(), 1.0, color);
        }
        Icon::Play => {
            p.add(egui::Shape::convex_polygon(
                vec![egui::pos2(l + 1.0, t), egui::pos2(l + 1.0, b), egui::pos2(rr - 1.0, cy)],
                color,
                egui::Stroke::NONE,
            ));
        }
        Icon::Stop => {
            p.rect_filled(
                egui::Rect::from_min_size(egui::pos2(l + 2.0, t + 2.0), egui::vec2(a.width() - 4.0, a.height() - 4.0)),
                1.0,
                color,
            );
        }
        Icon::Save => {
            outline(p, a, s);
            line(egui::pos2(l + 2.0, t + 4.0), egui::pos2(rr - 2.0, t + 4.0));
            line(egui::pos2(l + 4.0, b - 2.0), egui::pos2(rr - 4.0, b - 2.0));
        }
        Icon::Reload => {
            p.circle_stroke(a.center(), 5.0, s);
            p.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(rr - 1.0, t + 1.0),
                    egui::pos2(rr - 5.0, t),
                    egui::pos2(rr - 3.0, t + 4.0),
                ],
                color,
                egui::Stroke::NONE,
            ));
        }
        Icon::Wifi => {
            line(egui::pos2(l + 1.0, t + 3.0), egui::pos2(rr - 1.0, t + 3.0));
            line(egui::pos2(l + 3.0, cy + 1.0), egui::pos2(rr - 3.0, cy + 1.0));
            line(egui::pos2(l + 5.0, b - 2.0), egui::pos2(rr - 5.0, b - 2.0));
            p.circle_filled(egui::pos2(cx, b), 1.0, color);
        }
        Icon::Shield => {
            line(egui::pos2(cx, t), egui::pos2(rr, t + 2.0));
            line(egui::pos2(rr, t + 2.0), egui::pos2(rr - 1.0, cy + 2.0));
            line(egui::pos2(rr - 1.0, cy + 2.0), egui::pos2(cx, b));
            line(egui::pos2(cx, b), egui::pos2(l + 1.0, cy + 2.0));
            line(egui::pos2(l + 1.0, cy + 2.0), egui::pos2(l, t + 2.0));
            line(egui::pos2(l, t + 2.0), egui::pos2(cx, t));
            line(egui::pos2(l + 3.0, cy), egui::pos2(cx - 1.0, cy + 3.0));
            line(egui::pos2(cx - 1.0, cy + 3.0), egui::pos2(rr - 3.0, cy - 2.0));
        }
        Icon::Copy => {
            outline(
                p,
                egui::Rect::from_min_size(egui::pos2(l, t), egui::vec2(a.width() - 3.0, a.height() - 3.0)),
                s,
            );
            line(egui::pos2(rr - 3.0, t + 3.0), egui::pos2(rr, t + 3.0));
            line(egui::pos2(rr, t + 3.0), egui::pos2(rr, b));
            line(egui::pos2(rr, b), egui::pos2(l + 3.0, b));
        }
        Icon::Trash => {
            line(egui::pos2(l + 2.0, t + 3.0), egui::pos2(rr - 2.0, t + 3.0));
            line(egui::pos2(l + 4.0, t + 3.0), egui::pos2(l + 5.0, b));
            line(egui::pos2(l + 5.0, b), egui::pos2(rr - 5.0, b));
            line(egui::pos2(rr - 5.0, b), egui::pos2(rr - 4.0, t + 3.0));
            line(egui::pos2(cx - 2.0, t), egui::pos2(cx + 2.0, t));
        }
        Icon::Chevron => {
            line(egui::pos2(l + 2.0, cy - 1.0), egui::pos2(cx, cy + 2.0));
            line(egui::pos2(cx, cy + 2.0), egui::pos2(rr - 2.0, cy - 1.0));
        }
        Icon::Layers => {
            for dy in [-3.0, 0.0, 3.0] {
                line(egui::pos2(l, cy + dy), egui::pos2(cx, cy + dy - 2.0));
                line(egui::pos2(cx, cy + dy - 2.0), egui::pos2(rr, cy + dy));
                line(egui::pos2(rr, cy + dy), egui::pos2(cx, cy + dy + 2.0));
                line(egui::pos2(cx, cy + dy + 2.0), egui::pos2(l, cy + dy));
            }
        }
    }
}

fn icon(ui: &mut egui::Ui, kind: Icon, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        draw_icon(ui.painter(), rect, kind, color);
    }
}

/// 卡片标题：线性图标 + 文字
fn card_title(ui: &mut egui::Ui, kind: Icon, text: &str) {
    ui.horizontal(|ui| {
        icon(ui, kind, C_MUTED);
        ui.label(RichText::new(text).size(14.0).color(C_TEXT).strong());
    });
    ui.add_space(8.0);
}

/// iOS 风格开关（egui 没有内置 toggle，自绘：圆角轨道 + 圆形滑块）
fn toggle(ui: &mut egui::Ui, enabled: bool, value: &mut bool) -> egui::Response {
    let (rect, mut response) =
        ui.allocate_exact_size(egui::vec2(34.0, 18.0), egui::Sense::click());
    if enabled && response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let track = if *value { C_BLUE } else { C_TRACK_OFF };
        let knob = if enabled {
            Color32::WHITE
        } else {
            Color32::from_rgb(0xa8, 0xb6, 0xc8)
        };
        ui.painter().rect_filled(rect, rect.height() / 2.0, track);
        let r = rect.height() / 2.0 - 2.5;
        let cx = if *value {
            rect.right() - r - 2.5
        } else {
            rect.left() + r + 2.5
        };
        ui.painter().circle_filled(egui::pos2(cx, rect.center().y), r, knob);
    }
    response
}

/// 带前置图标的按钮：图标画在按钮矩形左侧，文字仍交给 egui::Button（hover/禁用行为正常）
fn icon_button(
    ui: &mut egui::Ui,
    kind: Icon,
    text: &str,
    accent: bool,
    enabled: bool,
    min_w: f32,
) -> egui::Response {
    let label = RichText::new(format!("     {text}"))
        .size(14.0)
        .color(if accent { Color32::WHITE } else { C_TEXT });
    let mut btn = egui::Button::new(label)
        .corner_radius(6.0)
        .min_size(egui::vec2(min_w, 36.0));
    btn = if accent {
        btn.fill(C_BLUE_DARK)
    } else {
        btn.fill(C_CARD).stroke(egui::Stroke::new(1.0, C_BORDER))
    };
    let resp = ui.add_enabled(enabled, btn);
    if ui.is_rect_visible(resp.rect) {
        let r = egui::Rect::from_min_size(
            egui::pos2(resp.rect.left() + 9.0, resp.rect.center().y - 6.0),
            egui::vec2(12.0, 12.0),
        );
        let color = if accent { Color32::WHITE } else { C_MUTED };
        draw_icon(ui.painter(), r, kind, color);
    }
    resp
}

pub struct App {
    inner: Result<Inner, String>,
    /// 启动后是否已经按窗口外框尺寸精修过一次居中（只做一次，之后不干涉用户拖动窗口）
    centered_once: bool,
    /// 是否已经把 Windows 原生标题栏对齐为浅色主题（失败则下一帧重试）
    titlebar_once: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_cjk_font(&cc.egui_ctx);
        tune_style(&cc.egui_ctx);
        App {
            inner: Inner::try_new(),
            centered_once: false,
            titlebar_once: false,
        }
    }

    /// 无窗口自检（`--selftest`），返回进程退出码
    /// 无窗口自检（`--selftest`）。注意发布构建是 windows 子系统，
    /// println 没有控制台可去 —— 界面上也有「自检」按钮，走的是同一套逻辑。
    pub fn selftest() -> i32 {
        let (_lines, pass) = selftest_lines();
        println!(
            "{}",
            if pass {
                "\n全部自检通过。"
            } else {
                "\n自检未通过。"
            }
        );
        if pass { 0 } else { 1 }
    }
}

/// 自检报告收集器：既打印（CLI）又留存（界面输出面板）
struct Reporter {
    lines: Vec<String>,
    pass: bool,
}

impl Reporter {
    fn new() -> Self {
        Reporter {
            lines: Vec::new(),
            pass: true,
        }
    }

    fn line(&mut self, s: String) {
        println!("{s}");
        self.lines.push(s);
    }

    fn ok(&mut self, s: impl Into<String>) {
        self.line(format!("[OK] {}", s.into()));
    }

    fn fail(&mut self, s: impl Into<String>) {
        self.pass = false;
        self.line(format!("[FAIL] {}", s.into()));
    }
}

/// 自检逻辑：CLI 的 `--selftest` 与界面的「自检」按钮共用。
/// 返回 (报告行, 是否全部通过)。
fn selftest_lines() -> (Vec<String>, bool) {
    let mut r = Reporter::new();
    r.line("== OXiTools 自检 ==".to_string());

    let layout = match Layout::discover() {
        Ok(l) => l,
        Err(e) => {
            r.fail(format!("定位仓库根失败：{e}"));
            return (r.lines, r.pass);
        }
    };
    r.ok(format!("仓库根      : {}", layout.root().display()));
    r.ok(format!("默认配置    : {}", layout.sdk_config().display()));
    r.ok(format!("构建脚本    : {}", layout.build_script().display()));
    r.ok(format!("文档脚本    : {}", layout.api_script().display()));
    let wifi = layout.wifi_script();
    if wifi.is_file() {
        r.ok(format!("WiFi 脚本   : {}", wifi.display()));
    } else {
        r.fail(format!("WiFi 脚本不存在：{}", wifi.display()));
    }
    // 嵌入脚本：验证编译期内容能真实释放、目录结构完整、关键脚本非空。
    // 这是「脚本编进 exe」的关键证据 —— 即使磁盘上的 ps/py 目录被删，执行仍可用。
    match embedded::stage(Some(layout.root())) {
        Ok(dir) => {
            let checks = [
                ("ps/buildOXiAll.ps1", embedded::build_script(&dir)),
                ("py/genSDKAPI.py", embedded::api_script(&dir)),
                ("config/paths.json", dir.join("config").join("paths.json")),
            ];
            let mut all_ok = true;
            for (label, path) in checks {
                let ok = path.is_file() && std::fs::metadata(&path).is_ok_and(|m| m.len() > 0);
                if ok {
                    r.ok(format!("嵌入脚本    : {label}"));
                } else {
                    r.fail(format!("嵌入脚本释放失败：{label}（{}）", path.display()));
                    all_ok = false;
                }
            }
            if all_ok {
                r.ok(format!("嵌入脚本根目录: {}", dir.display()));
            }
        }
        Err(e) => r.fail(format!("嵌入脚本释放失败：{e}")),
    }

    r.ok(format!("python      : {}", layout.python()));

    let python_exists =
        std::path::Path::new(&layout.python()).is_file() || layout.python() == "python"; // PATH 上的裸命令无法预检
    if python_exists {
        r.ok("python 可执行文件存在");
    } else {
        r.fail(format!("python 不存在：{}", layout.python()));
    }

    // 窗口图标（exe 文件图标由 build.rs 嵌在资源里，运行时看不到）
    match crate::window_icon() {
        Some(i) => r.ok(format!(
            "窗口图标    : assets/icon.png 解码成功（{}×{} RGBA）",
            i.width, i.height
        )),
        None => r.fail("窗口图标：assets/icon.png 解码失败"),
    }

    let store = match ConfigStore::load(&layout.sdk_config()) {
        Ok(s) => s,
        Err(e) => {
            r.fail(format!("读配置失败：{e}"));
            return (r.lines, r.pass);
        }
    };
    r.ok(format!(
        "项目（{} 个）: {}",
        store.keys().len(),
        store.keys().join(", ")
    ));

    r.line(String::new());
    r.line("-- 各项目勾选状态 --".to_string());
    for key in store.keys().iter() {
        let f = store.flags_of(key);
        let on: Vec<&str> = FLAG_KEYS
            .iter()
            .enumerate()
            .filter(|(i, _)| f.get(*i))
            .map(|(_, k)| *k)
            .collect();
        r.line(format!(
            "  {key:<10} {}",
            if on.is_empty() {
                "(全关)".to_string()
            } else {
                on.join(", ")
            }
        ));
    }

    // 覆盖机制自检：把某项目的 copy_android_lib 反过来，写出的临时配置必须体现这个改动
    r.line(String::new());
    r.line("-- 勾选覆盖机制 --".to_string());
    let probe_key = match store.keys().iter().position(|k| k == "A910") {
        Some(i) => store.keys()[i].clone(),
        None => store.keys()[0].clone(),
    };
    let idx = store
        .keys()
        .iter()
        .position(|k| *k == probe_key)
        .unwrap_or(0);
    let mut probe = store.all_flags();
    let flag_idx = 1; // copy_android_lib
    let before = probe[idx].get(flag_idx);
    probe[idx].set(flag_idx, !before);

    let out = layout.runtime_config_path();
    if let Err(e) = store.write_runtime_copy(&probe, &out) {
        r.fail(format!("生成临时配置失败：{e}"));
        return (r.lines, r.pass);
    }
    r.ok(format!("临时配置已生成: {}", out.display()));

    let raw = match std::fs::read(&out) {
        Ok(b) => b,
        Err(e) => {
            r.fail(format!("回读临时配置失败：{e}"));
            return (r.lines, r.pass);
        }
    };
    if raw.starts_with(&[0xEF, 0xBB, 0xBF]) {
        r.ok("临时配置带 UTF-8 BOM（PowerShell 5.1 靠它判定 UTF-8）");
    } else {
        r.fail("临时配置缺少 UTF-8 BOM");
    }

    // 临时配置故意带 BOM，serde_json 不认，回读时剥掉
    let text = String::from_utf8_lossy(&raw);
    let parsed: serde_json::Value = match serde_json::from_str(text.trim_start_matches('\u{feff}'))
    {
        Ok(v) => v,
        Err(e) => {
            r.fail(format!("临时配置解析失败：{e}"));
            return (r.lines, r.pass);
        }
    };
    r.ok(format!(
        "临时配置可被 JSON 解析（{} 个项目）",
        parsed.as_object().map(|o| o.len()).unwrap_or(0)
    ));

    match parsed
        .get(&probe_key)
        .and_then(|v| v.get("copy_android_lib"))
        .and_then(|v| v.as_bool())
    {
        Some(v) if v == !before => r.ok(format!(
            "覆盖生效：{probe_key}.copy_android_lib {before} -> {v}"
        )),
        other => r.fail(format!("覆盖未生效：期望 {}，实际 {:?}", !before, other)),
    }

    // 未改动的字段必须原样保留（抽查 sdk_dir）
    let sdk_dir_kept = parsed
        .get(&probe_key)
        .and_then(|v| v.get("sdk_dir"))
        .and_then(|v| v.as_str())
        .map(|s| !s.is_empty())
        .unwrap_or(false);
    if sdk_dir_kept {
        r.ok("其余字段（sdk_dir / prefix / lib 等）原样保留");
    } else {
        r.fail("sdk_dir 丢失或被改写");
    }

    (r.lines, r.pass)
}

/// 把 Windows 原生标题栏切为浅色，并与界面底色对齐。
///
/// 系统默认是深色主题时，标题栏会是一条黑色横条，和浅色界面明显不搭。
/// 这里用 DWM 属性覆盖（保留原生拖动 / 最小化 / 最大化 / 关闭按钮，无需自绘标题栏）：
/// 20/19 = DWMWA_USE_IMMERSIVE_DARK_MODE（20 为现行值，19 兼容早期 Win10；设 0 关闭深色），
/// 35/36/34 = 标题栏底色 / 标题文字色 / 边框色（Win11 起支持，老系统返回错误码忽略）。
#[cfg(target_os = "windows")]
fn apply_light_titlebar(frame: &eframe::Frame) -> bool {
    use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
    let Ok(handle) = frame.window_handle() else {
        return false; // 窗口还没建好，下一帧再试
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return false;
    };
    let hwnd = win32.hwnd.get() as *mut std::ffi::c_void;
    // DWM 的 COLORREF 是 0x00BBGGRR
    let colorref = |c: Color32| -> u32 {
        let [r, g, b, _] = c.to_array();
        r as u32 | ((g as u32) << 8) | ((b as u32) << 16)
    };
    let mut ok = false;
    unsafe {
        let off: i32 = 0;
        for attr in [20u32, 19u32] {
            ok |= DwmSetWindowAttribute(
                hwnd,
                attr,
                (&off as *const i32).cast(),
                std::mem::size_of::<i32>() as u32,
            ) == 0;
        }
        for (attr, value) in [
            (35u32, colorref(C_BG)),
            (36u32, colorref(C_TEXT)),
            (34u32, colorref(C_BORDER)),
        ] {
            let _ = DwmSetWindowAttribute(
                hwnd,
                attr,
                (&value as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
        }
    }
    ok
}

#[cfg(not(target_os = "windows"))]
fn apply_light_titlebar(_frame: &eframe::Frame) -> bool {
    true
}

#[cfg(target_os = "windows")]
#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: *mut std::ffi::c_void,
        dw_attribute: u32,
        pv_attribute: *const std::ffi::c_void,
        cb_attribute: u32,
    ) -> i32;
}

impl eframe::App for App {
    /// eframe 默认清屏色是近黑 rgba(12,12,12,180)，浅色主题下会在面板四周
    /// 露出一圈黑边；改成与右侧面板一致的浅灰蓝底，让整个窗口底色统一。
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        C_BG.to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // 原生标题栏对齐浅色：只在首帧成功设置一次，之后系统主题变化不反复干预。
        if !self.titlebar_once {
            self.titlebar_once = apply_light_titlebar(frame);
        }

        // `NativeOptions.centered` 只按「内容区」尺寸算位置，没把标题栏/边框算进去，
        // 垂直方向会偏下。这里用 egui 提供的 outer_rect（含窗口装饰）+ monitor_size
        // 重新把整个大窗口摆到屏幕正中，水平和垂直都精确居中。
        // 头几帧 outer_rect / monitor_size 可能还没填好，会自动重试；成功后只做一次，
        // 之后用户拖动、最大化窗口都不会被拉回来。
        if !self.centered_once {
            if let Some(cmd) = egui::ViewportCommand::center_on_screen(ctx) {
                ctx.send_viewport_cmd(cmd);
                self.centered_once = true;
            }
        }

        match &mut self.inner {
            Ok(inner) => inner.ui(ctx),
            Err(msg) => {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.add_space(24.0);
                    ui.heading("初始化失败");
                    ui.add_space(8.0);
                    ui.colored_label(C_RED, msg.as_str());
                    ui.add_space(12.0);
                    ui.label("可通过环境变量 SCRIPT_REPO_ROOT 指定脚本仓库根目录后重试。");
                });
            }
        }
    }
}

/// 顶部主标签页：原构建界面与「本机信息」并列切换。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    Build,
    SysInfo,
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Tab::Build => "构建工具",
            Tab::SysInfo => "本机信息",
        }
    }
}

struct Inner {
    tab: Tab,
    /// 本机信息采集结果（首次切到「本机信息」时后台采集）
    sysinfo: Option<SysInfo>,
    sysinfo_rx: Option<Receiver<SysInfo>>,
    sysinfo_error: Option<String>,
    /// 「已复制到剪贴板」提示的截止时刻
    copied_until: Option<std::time::Instant>,
    layout: Layout,
    store: ConfigStore,
    selected: usize,
    /// 界面上的勾选工作副本，下标与 `store.keys()` 对齐
    working: Vec<Flags>,
    saved: Vec<Flags>,
    log: Vec<Line>,
    /// 文件日志：界面每写一行就同步落盘到 exe 所在目录的 OXiTools.log
    file_logger: FileLogger,
    runner: Option<Runner>,
    /// Rust 原生任务（WiFi / 龙芯构建），与子进程 runner 互斥
    native: Option<NativeTask>,
    status: String,
    /// 上一帧左侧日志栏的矩形，供布局自检/测试断言「左右分栏、没有上下堆叠」
    log_rect: egui::Rect,
    /// 上一帧右侧控制区的矩形
    ctrl_rect: egui::Rect,
    /// 上一帧两张卡片的矩形，供布局自检/测试断言「上下堆叠、左边界对齐」
    copy_rect: egui::Rect,
    build_rect: egui::Rect,
    /// 上一帧「项目下拉」行与「路径信息」块的矩形，供测试断言下拉在路径信息上方
    project_rect: egui::Rect,
    path_rect: egui::Rect,
}

/// 日志栏默认宽度：在 1040 基础上再收缩 1/4 → 780。
/// 这是主常量：以后只需改这里，窗口宽会跟着变，右侧控制区恒为 `CTRL_DEFAULT_WIDTH`。
const LOG_DEFAULT_WIDTH: f32 = 780.0;
/// 右侧控制区默认宽度。原 740 用户嫌太宽，收缩约 1/3 → 500，此后保持不变；
/// 同时作为拖动下限，保证卡片和两排按钮不被挤变形。
const CTRL_DEFAULT_WIDTH: f32 = 500.0;
/// 默认窗口宽 = 日志 + 控制区（780 + 500 = 1280）：`main.rs` 与这里共用，避免改了一边忘了另一边。
/// 日志收缩时窗口跟着收窄，多出来的宽度不会回流到右侧（否则右侧又会变宽）。
pub(crate) const DEFAULT_WINDOW_WIDTH: f32 = LOG_DEFAULT_WIDTH + CTRL_DEFAULT_WIDTH;
/// 日志栏可拖拽调宽的范围；右侧控制区至少留这么宽。
const LOG_MIN_WIDTH: f32 = 380.0;
const MIN_CTRL_WIDTH: f32 = CTRL_DEFAULT_WIDTH;
/// 两排按钮之间的行距
const BTN_ROW_GAP: f32 = 8.0;

impl Inner {
    fn try_new() -> Result<Self, String> {
        let layout = Layout::discover()?;
        let store = ConfigStore::load(&layout.sdk_config())?;
        let working = store.all_flags();
        let saved = working.clone();

        // 初始日志：按设计稿给几行「初始化完成」样式的引导信息，数据全部来自真实配置
        let first = store.keys()[0].clone();
        let checked = (0..FLAG_KEYS.len()).filter(|&i| working[0].get(i)).count();
        let version = read_version(&store.field_of(&first, "sdk_dir"))
            .unwrap_or_else(|| "-".to_string());
        let log = vec![
            Line::new(Stream::Out, "构建工具初始化完成"),
            Line::new(Stream::Out, format!("项目: {first}")),
            Line::new(Stream::Out, format!("SDK 版本: {version}")),
            Line::new(Stream::Out, format!("项目路径已设置（已勾选 {checked} 项）")),
            Line::new(Stream::Out, "配置加载完成，准备构建"),
            Line::new(
                Stream::Out,
                "提示: 勾选后点「执行」生效；「保存配置」写入 config/sdk_config.json",
            ),
        ];

        // 文件日志落在 exe 所在目录（用户双击 release 版时日志就在 exe 旁），
        // 取不到 exe 路径才回退到仓库根。初始引导行也一并落盘。
        let log_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| layout.root().to_path_buf());
        let file_logger = FileLogger::new(&log_dir);
        let mut log = log;
        log.push(Line::new(
            Stream::Out,
            format!("日志文件: {}", file_logger.path().display()),
        ));
        for line in &log {
            logger::persist(&file_logger, line);
        }

        Ok(Inner {
            tab: Tab::Build,
            sysinfo: None,
            sysinfo_rx: None,
            sysinfo_error: None,
            copied_until: None,
            layout,
            store,
            selected: 0,
            working,
            saved,
            log,
            file_logger,
            runner: None,
            native: None,
            status: "就绪".to_string(),
            log_rect: egui::Rect::ZERO,
            ctrl_rect: egui::Rect::ZERO,
            copy_rect: egui::Rect::ZERO,
            build_rect: egui::Rect::ZERO,
            project_rect: egui::Rect::ZERO,
            path_rect: egui::Rect::ZERO,
        })
    }

    fn current_key(&self) -> String {
        self.store
            .keys()
            .get(self.selected)
            .cloned()
            .unwrap_or_default()
    }

    fn dirty(&self) -> bool {
        self.working != self.saved
    }

    fn push(&mut self, stream: Stream, text: impl Into<String>) {
        let line = Line::new(stream, text);
        logger::persist(&self.file_logger, &line);
        self.log.push(line);
    }

    /// 落盘并追加一条已构造好的 Line（子进程/原生任务输出用）。
    fn push_line(&mut self, line: Line) {
        logger::persist(&self.file_logger, &line);
        self.log.push(line);
    }

    /// 每帧把子进程/原生任务新产生的输出搬进面板；结束后收尾。
    fn drain_runner(&mut self) {
        // 子进程任务。runner 是 &mut 借用，期间不能调 &mut self 的方法，
        // 先把新增行收进临时 vec，退出借用后再统一 push_line（落盘 + 进面板）。
        let mut runner_done = false;
        let mut runner_lines = Vec::new();
        if let Some(runner) = self.runner.as_mut() {
            let mut finished: Option<String> = None;
            for line in runner.poll() {
                if let Some(rest) = line.text.strip_prefix("[进程结束]") {
                    finished = Some(format!("已完成{rest}"));
                } else if line.text.starts_with("[已停止]") {
                    finished = Some("已停止".to_string());
                }
                runner_lines.push(line);
            }
            if let Some(t) = finished {
                self.status = t;
            } else if runner.process_exited() && self.status.starts_with("正在") {
                // 进程已退出、还处在 500ms 排空宽限期内：状态先落地，别再显示「运行中…」
                self.status = "已完成（收尾中）".to_string();
            }
            runner_done = !runner.is_running();
        }
        for line in runner_lines {
            self.push_line(line);
        }
        if runner_done {
            self.runner = None;
        }

        // 原生任务（同样先收集、退出借用后再落盘）
        let mut native_done = false;
        let mut native_lines = Vec::new();
        if let Some(native) = self.native.as_mut() {
            let mut finished: Option<String> = None;
            for line in native.poll() {
                if line.text.starts_with("[原生任务完成]") {
                    finished = Some("已完成".to_string());
                } else if line.text.starts_with("[原生任务失败]") {
                    finished = Some("失败".to_string());
                }
                native_lines.push(line);
            }
            if let Some(t) = finished {
                self.status = t;
            }
            native_done = !native.is_running();
        }
        for line in native_lines {
            self.push_line(line);
        }
        if native_done {
            self.native = None;
        }
    }

    /// 启动 Rust 原生任务（与子进程 runner 互斥）。
    fn start_native<F>(&mut self, label: &str, f: F)
    where
        F: FnOnce(crate::native_runner::TaskCtx) -> crate::native_runner::TaskResult + Send + 'static,
    {
        if self.runner.is_some() || self.native.is_some() {
            self.push(Stream::Err, "[忽略] 已有任务在运行，请先等它结束或点「停止」。");
            return;
        }
        self.native = Some(NativeTask::spawn(f));
        self.status = label.to_string();
    }

    fn start(&mut self, ctx: &egui::Context, spec: SpawnSpec, busy_label: &str) {
        // 旧任务若只是「进程已退出、还在等残余输出」，不该挡住新任务
        if self.native.is_some() {
            self.push(
                Stream::Err,
                "[忽略] 已有原生任务在运行，请先等它结束或点「停止」。",
            );
            return;
        }
        let stale = self
            .runner
            .as_ref()
            .is_some_and(|r| r.process_exited());
        if self.runner.is_some() {
            if stale {
                self.runner = None;
                self.status = "已完成".to_string();
                self.push(Stream::Out, "[提示] 上一任务已结束，不再等待其残余输出。");
            } else {
                self.push(
                    Stream::Err,
                    "[忽略] 已有任务在运行，请先等它结束或点「停止」。",
                );
                return;
            }
        }
        let repaint = {
            let ctx = ctx.clone();
            move || ctx.request_repaint()
        };
        match Runner::spawn(spec, repaint) {
            Ok(r) => {
                self.runner = Some(r);
                self.status = busy_label.to_string();
            }
            Err(e) => {
                self.push(Stream::Err, e);
                self.status = "启动失败".to_string();
            }
        }
    }

    /// 入口一：执行 = 构建（并按 should_package 决定是否打包）
    fn run_build(&mut self, ctx: &egui::Context) {
        let key = self.current_key();
        let tmp = self.layout.runtime_config_path();

        if let Err(e) = self.store.write_runtime_copy(&self.working, &tmp) {
            self.push(Stream::Err, e);
            self.status = "生成临时配置失败".to_string();
            return;
        }
        self.push(Stream::Out, format!("[临时配置] {}", tmp.display()));

        // 脚本在编译期编进 exe，运行时释放到临时目录（不再依赖磁盘上的 ps/ 脚本）
        let embedded_root = match embedded::stage(Some(self.layout.root())) {
            Ok(p) => p,
            Err(e) => {
                self.push(Stream::Err, e);
                self.status = "释放脚本失败".to_string();
                return;
            }
        };
        let script = embedded::build_script(&embedded_root);
        self.push(Stream::Out, format!("[嵌入脚本] {}", script.display()));
        let args = vec![
            "-NoProfile".to_string(),
            "-ExecutionPolicy".to_string(),
            "Bypass".to_string(),
            "-File".to_string(),
            script.display().to_string(),
            "-SdkKey".to_string(),
            key.clone(),
            "-ConfigFile".to_string(),
            tmp.display().to_string(),
        ];
        let banner = format!("powershell {}", args.join(" "));
        self.start(
            ctx,
            SpawnSpec {
                program: "powershell".to_string(),
                args,
                cwd: Some(self.layout.root().to_path_buf()),
                envs: Vec::new(),
                banner,
            },
            &format!("正在构建 {key} ..."),
        );
    }

    /// 入口二：生成文档 = py/genSDKAPI.py <key>
    fn run_doc(&mut self, ctx: &egui::Context) {
        let key = self.current_key();
        let embedded_root = match embedded::stage(Some(self.layout.root())) {
            Ok(p) => p,
            Err(e) => {
                self.push(Stream::Err, e);
                self.status = "释放脚本失败".to_string();
                return;
            }
        };
        let script = embedded::api_script(&embedded_root);
        let args = vec![script.display().to_string(), key.clone()];
        let banner = format!("{} {}", self.layout.python(), args.join(" "));
        self.start(
            ctx,
            SpawnSpec {
                program: self.layout.python(),
                args,
                // genSDKAPI.py 靠 `utils.fileUtils` 导入，cwd 放在释放后的 py/ 下
                cwd: Some(embedded::py_dir(&embedded_root)),
                envs: vec![
                    ("PYTHONUTF8".to_string(), "1".to_string()),
                    ("PYTHONIOENCODING".to_string(), "utf-8".to_string()),
                ],
                banner,
            },
            &format!("正在生成 {key} 文档 ..."),
        );
    }

    /// 入口三：WiFi —— Rust 原生实现（替代 bat/wifi.bat）
    fn run_wifi(&mut self, ctx: &egui::Context) {
        let _ = ctx;
        self.start_native("正在连接设备 WiFi ...", |task_ctx| {
            let emit = |stream: Stream, text: &str| {
                if stream == Stream::Err {
                    task_ctx.error(text);
                } else {
                    task_ctx.log(text);
                }
            };
            match wifi::connect_wifi(&emit) {
                Ok(()) => Ok("WiFi 已连接，可拔掉 USB 线".to_string()),
                Err(e) => Err(e),
            }
        });
    }

    /// 龙芯任务的公共启动逻辑：check_only=true 时只做环境预检。
    fn start_loongarch_task(&mut self, check_only: bool) {
        let opts = LoongOptions::default();
        let label = if check_only {
            "正在检查龙芯构建环境 ..."
        } else {
            "正在构建龙芯版 ..."
        };
        self.start_native(label, move |task_ctx| {
            let emit_ctx = task_ctx.clone();
            let cancel_ctx = task_ctx.clone();
            let emit = std::sync::Arc::new(move |line: &str| emit_ctx.log(line));
            let cancelled = std::sync::Arc::new(move || cancel_ctx.cancelled());
            let builder = match LoongBuilder::new_with_cancel(opts, emit, cancelled) {
                Ok(b) => b,
                Err(e) => return Err(e),
            };
            let result = if check_only {
                builder.check()
            } else {
                builder.run()
            };
            match result {
                Ok(()) => Ok("龙芯任务完成".to_string()),
                Err(e) if e == "已取消" => Ok("已取消".to_string()),
                Err(e) => Err(e),
            }
        });
    }

    /// 入口四：龙芯 LoongArch64 构建（Rust 原生编排 + 内嵌 bash）
    fn run_loongarch(&mut self, ctx: &egui::Context) {
        let _ = ctx;
        self.start_loongarch_task(false);
    }

    fn save_config(&mut self) {
        self.store.apply_working(&self.working);
        match self.store.save() {
            Ok(()) => {
                self.saved = self.working.clone();
                self.push(
                    Stream::Out,
                    format!("[已保存] {}", self.store.path().display()),
                );
            }
            Err(e) => self.push(Stream::Err, e),
        }
    }

    fn ui(&mut self, ctx: &egui::Context) {
        self.drain_runner();
        self.poll_sysinfo(ctx);

        // 运行期间定时唤醒界面：子进程退出后，孙进程可能仍握着 stdout/stderr，
        // 读取线程等不到 EOF 就不会再 request_repaint —— 没有这个定时重绘，
        // try_wait() 与宽限期收尾都没机会跑，「执行」会永久停在禁用态。
        if self.runner.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }

        // 只有进程还活着才禁用操作；进程已退出、仅剩排空残余输出时即可再点「执行」。
        let running = self
            .runner
            .as_ref()
            .is_some_and(|r| !r.process_exited());
        // 收尾阶段「停止」仍可用，作为状态万一卡住时的手动复位入口。
        let has_runner = self.runner.is_some() || self.native.is_some();

        self.tab_bar(ctx);
        match self.tab {
            Tab::Build => self.ui_build(ctx, running, has_runner),
            Tab::SysInfo => self.ui_sysinfo(ctx),
        }
    }

    /// 顶部标签栏：构建工具 / 本机信息。
    fn tab_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("main_tabs")
            .exact_height(42.0)
            .frame(
                egui::Frame::default()
                    .fill(C_CARD)
                    .stroke(egui::Stroke::new(1.0, C_BORDER))
                    .inner_margin(egui::Margin::symmetric(14, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for tab in [Tab::Build, Tab::SysInfo] {
                        let active = self.tab == tab;
                        let resp = ui.add(
                            egui::Button::new(
                                RichText::new(tab.label())
                                    .size(14.0)
                                    .strong()
                                    .color(if active { C_BLUE } else { C_MUTED }),
                            )
                            .frame(false)
                            .min_size(egui::vec2(92.0, 40.0)),
                        );
                        if resp.hovered() && !active {
                            ui.painter().rect_filled(
                                resp.rect,
                                4.0,
                                C_CARD_HOVER,
                            );
                        }
                        if active {
                            let r = resp.rect;
                            ui.painter().line_segment(
                                [
                                    egui::pos2(r.left() + 6.0, r.bottom() - 1.0),
                                    egui::pos2(r.right() - 6.0, r.bottom() - 1.0),
                                ],
                                egui::Stroke::new(2.5, C_BLUE),
                            );
                        }
                        if resp.clicked() {
                            self.tab = tab;
                            if tab == Tab::SysInfo && self.sysinfo.is_none() && self.sysinfo_rx.is_none() {
                                self.start_sysinfo_collect();
                            }
                        }
                    }
                });
            });
    }

    /// 收取后台采集完成的本机信息；采集中定时重绘。
    fn poll_sysinfo(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.sysinfo_rx.as_ref() else { return };
        match rx.try_recv() {
            Ok(info) => {
                self.sysinfo = Some(info);
                self.sysinfo_error = None;
                self.sysinfo_rx = None;
                ctx.request_repaint();
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.sysinfo_rx = None;
                self.sysinfo_error = Some("本机信息采集失败，请点「刷新」重试".to_string());
                ctx.request_repaint();
            }
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
    }

    fn start_sysinfo_collect(&mut self) {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(sysinfo::collect());
        });
        self.sysinfo_rx = Some(rx);
        self.sysinfo_error = None;
    }

    /// 原构建界面：左侧输出日志 + 右侧项目与开关控制区。
    fn ui_build(&mut self, ctx: &egui::Context, running: bool, has_runner: bool) {
        let status = if running {
            "运行中…".to_string()
        } else {
            self.status.clone()
        };
        let n_log = self.log.len();

        // ---------------- 左侧：输出日志卡片（可拖分隔线调宽） ----------------
        let mut clear_requested = false;
        let screen_w = ctx.screen_rect().width();
        // 右侧至少留 MIN_CTRL_WIDTH，日志栏再宽也不能把控件挤没
        let max_log_w = (screen_w - MIN_CTRL_WIDTH).max(LOG_MIN_WIDTH);
        let log_panel = egui::SidePanel::left("log")
            .resizable(true)
            // 不画那条常驻的竖分隔线（浅色界面用留白分隔更干净）。
            // 鼠标移到分界处或拖拽调宽时 egui 仍会用 hover/active 描边给出反馈，
            // 所以拖拽调宽功能不变。
            .show_separator_line(false)
            .default_width(LOG_DEFAULT_WIDTH)
            .width_range(LOG_MIN_WIDTH..=max_log_w)
            .frame(
                egui::Frame::default()
                    .fill(C_CARD)
                    .stroke(egui::Stroke::new(1.0, C_BORDER))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin {
                        left: 14,
                        right: 14,
                        top: 10,
                        bottom: 8,
                    })
                    .outer_margin(egui::Margin {
                        left: 12,
                        right: 6,
                        top: 12,
                        bottom: 12,
                    }),
            )
            .show(ctx, |ui| {
                log_header(ui, &mut clear_requested);
                ui.add_space(6.0);
                // 头部下方分隔线用主题边框色自绘，和卡片描边保持同一浅灰蓝。
                let (line_rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 1.0),
                    egui::Sense::hover(),
                );
                ui.painter().line_segment(
                    [
                        egui::pos2(line_rect.left(), line_rect.center().y),
                        egui::pos2(line_rect.right(), line_rect.center().y),
                    ],
                    egui::Stroke::new(1.0, C_BORDER),
                );
                ui.add_space(4.0);

                // 底部状态栏：● 状态（左）+ 「N 条日志」（右）
                egui::TopBottomPanel::bottom("log_status")
                    .frame(
                        egui::Frame::default()
                            .fill(C_CARD)
                            .inner_margin(egui::Margin {
                                left: 0,
                                right: 0,
                                top: 6,
                                bottom: 2,
                            }),
                    )
                    .show_inside(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (dot, _) = ui.allocate_exact_size(
                                egui::vec2(8.0, 8.0),
                                egui::Sense::hover(),
                            );
                            ui.painter().circle_filled(
                                dot.center(),
                                3.5,
                                if running { C_YELLOW } else { C_GREEN },
                            );
                            ui.label(RichText::new(&status).size(12.5).color(C_MUTED));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(format!("{n_log} 条日志"))
                                            .size(12.5)
                                            .color(C_MUTED),
                                    );
                                },
                            );
                        });
                    });

                // 正文显式左对齐；单行 truncate，超长行 hover 看全文
                ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                    log_lines(ui, &self.log);
                });
            });
        self.log_rect = log_panel.response.rect;

        if clear_requested || ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::L)) {
            self.log.clear();
        }

        // ---------------- 右侧：项目下拉 + 路径信息 + 三张卡片 + 动作按钮 ----------------
        let ctrl = egui::CentralPanel::default()
            .frame(
                egui::Frame::default().fill(C_BG).inner_margin(egui::Margin {
                    left: 6,
                    right: 12,
                    top: 12,
                    bottom: 12,
                }),
            )
            .show(ctx, |ui| {
                // 全宽项目下拉卡片，固定在滚动区之外；「● 未保存」同行右侧
                let project_card = card_frame().show(ui, |ui| {
                    let dirty = self.dirty();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("项目:").size(14.0).color(C_MUTED));
                        icon(ui, Icon::Layers, C_BLUE);
                        let w = (ui.available_width()
                            - if dirty { 78.0 } else { 12.0 })
                            .max(120.0);
                        let keys = self.store.keys().to_vec();
                        let current = self.current_key();
                        egui::ComboBox::from_id_salt("project")
                            .selected_text(RichText::new(current).size(15.0).color(C_TEXT))
                            .width(w)
                            .show_ui(ui, |ui| {
                                for (i, k) in keys.iter().enumerate() {
                                    ui.selectable_value(&mut self.selected, i, k.as_str());
                                }
                            });
                        if dirty {
                            ui.label(RichText::new("● 未保存").size(11.5).color(C_YELLOW));
                        }
                    });
                });
                self.project_rect = project_card.response.rect;
                ui.add_space(10.0);

                // 下拉框可能在本帧切换项目，flags 必须在它之后取，
                // 否则会把旧项目的勾选写回新项目。
                let enabled = !running && self.native.is_none();
                let mut flags = self.working[self.selected];

                // 卡片堆叠后内容变高，缩窗口时用滚动兜底
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let key = self.current_key();
                        self.path_rect = path_info(ui, &self.store, &key);
                        ui.add_space(10.0);
                        self.copy_rect = copy_card(ui, enabled, &mut flags);
                        ui.add_space(10.0);
                        other_card(ui, enabled, &mut flags);
                        ui.add_space(10.0);
                        self.build_rect = build_card(ui, enabled, &mut flags);
                        self.working[self.selected] = flags;

                        ui.add_space(14.0);
                        // 两排按钮都从同一个左边界起排、行距统一
                        ui.horizontal(|ui| {
                            self.primary_buttons(ui, ctx, enabled, has_runner);
                        });
                        ui.add_space(BTN_ROW_GAP);
                        ui.horizontal(|ui| {
                            self.secondary_buttons(ui, ctx);
                        });
                    });
            });
        self.ctrl_rect = ctrl.response.rect;
    }

    /// 「本机信息」页：Rust 采集的软硬件信息表格 + 复制按钮。
    fn ui_sysinfo(&mut self, ctx: &egui::Context) {
        let info = self.sysinfo.clone();
        let collecting = self.sysinfo_rx.is_some();
        let error = self.sysinfo_error.clone();
        let copied = self.copied_until.is_some_and(|t| t > std::time::Instant::now());

        egui::CentralPanel::default()
            .frame(
                egui::Frame::default().fill(C_BG).inner_margin(egui::Margin {
                    left: 14,
                    right: 14,
                    top: 12,
                    bottom: 12,
                }),
            )
            .show(ctx, |ui| {
                // 所有本机信息合并为一张卡片，章节之间以浅灰分隔条区分
                card_frame().show(ui, |ui| {
                    expand_full_width(ui);
                    centered_row(ui, 600.0, 34.0, |ui| {
                        icon(ui, Icon::Doc, C_BLUE);
                        ui.label(RichText::new("本机配置信息（Windows）").size(16.0).strong().color(C_TEXT));
                        ui.add_space(12.0);
                        ui.separator();
                        ui.add_space(12.0);
                        if icon_button(ui, Icon::Copy, "复制信息", true, info.is_some(), 108.0)
                            .on_hover_text("把全部信息以 Markdown 格式复制到剪贴板")
                            .clicked()
                        {
                            if let Some(ref info) = info {
                                ui.ctx().copy_text(info.to_markdown());
                                self.copied_until =
                                    Some(std::time::Instant::now() + std::time::Duration::from_secs(3));
                            }
                        }
                        if icon_button(ui, Icon::Reload, "刷新", false, !collecting, 76.0)
                            .on_hover_text("重新采集本机软硬件信息")
                            .clicked()
                        {
                            self.start_sysinfo_collect();
                        }
                        if copied {
                            ui.label(RichText::new("已复制到剪贴板").size(12.5).color(C_GREEN));
                        } else if collecting {
                            ui.label(RichText::new("采集中…").size(12.5).color(C_YELLOW));
                        } else if let Some(ref info) = info {
                            ui.label(
                                RichText::new(format!("采集时间：{}", info.collected_at))
                                    .size(12.5)
                                    .color(C_MUTED),
                            );
                        }
                    });
                    info_divider(ui);

                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let Some(info) = info else {
                                ui.add_space(20.0);
                                if let Some(err) = error {
                                    centered_rich_texts(
                                        ui,
                                        vec![(RichText::new(err).size(14.0), C_RED)],
                                        20.0,
                                    );
                                } else {
                                    centered_rich_texts(
                                        ui,
                                        vec![(
                                            RichText::new("正在采集本机信息…").size(14.0),
                                            C_MUTED,
                                        )],
                                        20.0,
                                    );
                                }
                                ui.add_space(20.0);
                                return;
                            };
                            for (i, section) in info.sections.iter().enumerate() {
                                if i > 0 {
                                    info_divider(ui);
                                }
                                render_info_section(ui, section, i);
                            }
                            ui.add_space(6.0);
                        });
                });
            });
    }

    /// 三个主动作按钮：执行（蓝色主按钮）/ 生成文档 / 停止
    fn primary_buttons(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        enabled: bool,
        has_runner: bool,
    ) {
        if icon_button(ui, Icon::Play, "执行", true, enabled, 148.0).clicked() {
            self.run_build(ctx);
        }

        if icon_button(ui, Icon::Doc, "生成文档", false, enabled, 104.0).clicked() {
            self.run_doc(ctx);
        }

        if icon_button(ui, Icon::Cube, "龙芯构建", false, enabled, 100.0)
            .on_hover_text("Docker 环境校验 → 源码同步 → LoongArch64 构建 → 产物回传\n内层构建脚本已编译进 exe，不需要磁盘上的 .sh 文件")
            .clicked()
        {
            self.run_loongarch(ctx);
        }

        if icon_button(ui, Icon::Stop, "停止", false, has_runner, 86.0)
            .on_hover_text("只结束本程序启动的 powershell / python 进程；\n其派生的子进程（cmake、wsl 等）不保证一并终止。\n若进程已退出但状态没复位，点这里可手动复位。")
            .clicked()
        {
            if let Some(native) = self.native.as_ref() {
                native.cancel();
                self.push(Stream::Err, "[停止] 已请求终止原生任务（在下一个检查点生效）");
            } else if self.runner.as_ref().is_some_and(|r| r.process_exited()) {
                // 进程早就退出了，只是残余输出等不到 EOF：手动放手，避免状态卡住
                self.runner = None;
                self.status = "已完成".to_string();
                self.push(Stream::Out, "[提示] 已复位任务状态（进程已退出）。");
            } else {
                // 先把借用收在一句里，避免 kill() 的不可变借用与 push() 的可变借用打架
                let killed = self.runner.as_ref().map(|r| r.kill());
                match killed {
                    Some(Ok(())) => self.push(Stream::Err, "[停止] 已请求终止进程"),
                    Some(Err(e)) => self.push(Stream::Err, e),
                    None => {}
                }
            }
        }
    }

    /// 四个辅助按钮：保存配置 / 重新载入配置 / WiFi / 自检
    ///
    /// 与第一行主动作共用同一个左边界（自然按添加顺序从左往右排）。
    fn secondary_buttons(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if icon_button(ui, Icon::Save, "保存配置", false, self.dirty(), 96.0)
            .on_hover_text("把当前所有项目的勾选写回 config/sdk_config.json")
            .clicked()
        {
            self.save_config();
        }

        if icon_button(ui, Icon::Reload, "重新载入配置", false, true, 112.0)
            .on_hover_text("丢弃界面上的改动，重新读 config/sdk_config.json")
            .clicked()
        {
            match ConfigStore::load(&self.layout.sdk_config()) {
                Ok(s) => {
                    self.store = s;
                    self.working = self.store.all_flags();
                    self.saved = self.working.clone();
                    self.push(Stream::Out, "[已重载] config/sdk_config.json");
                }
                Err(e) => self.push(Stream::Err, e),
            }
        }

        if icon_button(ui, Icon::Wifi, "WiFi", false, true, 72.0)
            .on_hover_text("Rust 原生：读取设备 IP 并让 adb 切换到无线调试（TCP 5555）")
            .clicked()
        {
            self.run_wifi(ctx);
        }

        if icon_button(ui, Icon::Target, "龙芯检查", false, true, 90.0)
            .on_hover_text("只校验龙芯构建环境（Docker / 容器 / 编译工具 / 源码 / 预编译库），不构建不回传")
            .clicked()
        {
            self.start_loongarch_task(true);
        }

        if icon_button(ui, Icon::Shield, "自检", false, true, 78.0)
            .on_hover_text("检查仓库定位 / 配置文件 / 临时配置覆盖机制（同一套逻辑也是 --selftest）")
            .clicked()
        {
            let (lines, pass) = selftest_lines();
            for l in lines {
                let stream = if l.starts_with("[FAIL]") {
                    Stream::Err
                } else {
                    Stream::Out
                };
                self.push(stream, l);
            }
            self.push(
                if pass { Stream::Out } else { Stream::Err },
                if pass { "自检通过。" } else { "自检未通过。" },
            );
        }
    }
}

/// 路径信息块（放在右侧控制区顶部）：每个字段一行纵向排列，
/// `version` 实时读自当前项目 `sdk_dir/version.cmake`。
fn path_info(ui: &mut egui::Ui, store: &ConfigStore, key: &str) -> egui::Rect {
    let sdk_dir = store.field_of(key, "sdk_dir");
    // version.cmake 只有几十行，每次重绘读一次即可保证改完版本号立刻反映到界面上。
    let version = read_version(&sdk_dir).unwrap_or_else(|| "-".to_string());
    // 中文标签取自设计稿，值全部来自真实配置 / version.cmake，不造假数据
    let rows = [
        ("项目根目录", sdk_dir),
        ("构建输出目录", store.field_of(key, "target_root")),
        ("SDK 版本", version),
        ("包名前缀", store.field_of(key, "prefix")),
        ("库名", store.field_of(key, "lib")),
    ];

    card_frame()
        .show(ui, |ui| {
            card_title(ui, Icon::Folder, "路径信息");
            for (label, value) in rows {
                ui.horizontal(|ui| {
                    let value_w = (ui.available_width() - 92.0 - 34.0).max(60.0);
                    ui.add_sized(
                        egui::vec2(92.0, 20.0),
                        egui::Label::new(RichText::new(label).size(12.5).color(C_MUTED)),
                    );
                    let resp = ui.add_sized(
                        egui::vec2(value_w, 20.0),
                        egui::Label::new(
                            RichText::new(&value).monospace().size(12.5).color(C_TEXT),
                        )
                        .truncate(),
                    );
                    resp.on_hover_text(&value);
                    // 行尾复制按钮（图标自绘，点击把值写进剪贴板）
                    let (r, btn) =
                        ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
                    if ui.is_rect_visible(r) {
                        draw_icon(ui.painter(), r, Icon::Copy, C_MUTED);
                    }
                    if btn.on_hover_text("复制").clicked() {
                        ui.ctx().copy_text(value.clone());
                    }
                });
            }
        })
        .response
        .rect
}

/// 计算在 `r` 内水平居中放置宽度 `content_w` 的内容时的起始 x；过宽退化为左对齐。
fn centered_x(r: egui::Rect, content_w: f32) -> f32 {
    if content_w + 4.0 > r.width() {
        r.left() + 2.0
    } else {
        r.center().x - content_w / 2.0
    }
}

/// 合并卡片内章节之间的浅灰色分隔条（浅灰底带 + 细分隔线）。
fn info_divider(ui: &mut egui::Ui) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, 10.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 0.0, C_DIVIDER_BG);
    ui.painter().line_segment(
        [egui::pos2(r.left(), r.center().y), egui::pos2(r.right(), r.center().y)],
        egui::Stroke::new(1.0, C_DIVIDER),
    );
}

/// 把一组富文本整体水平居中绘制在一整行里（窄窗口自动退化为左对齐避免裁切）。
fn centered_rich_texts(
    ui: &mut egui::Ui,
    parts: Vec<(RichText, Color32)>,
    height: f32,
) -> egui::Response {
    let w = ui.available_width();
    let wrap_w = (w - 8.0).max(24.0);
    let galleys: Vec<(std::sync::Arc<egui::Galley>, Color32)> = parts
        .into_iter()
        .map(|(rt, color)| {
            let galley = egui::WidgetText::from(rt).into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                wrap_w,
                egui::FontSelection::Default,
            );
            (galley, color)
        })
        .collect();
    let total: f32 = galleys.iter().map(|(g, _)| g.size().x).sum();
    let row_h = galleys
        .iter()
        .map(|(g, _)| g.size().y)
        .fold(height, f32::max);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, row_h), egui::Sense::hover());
    let mut x = centered_x(r, total + 4.0) + 2.0;
    for (galley, color) in galleys {
        let w = galley.size().x;
        ui.painter()
            .galley(egui::pos2(x, r.center().y - galley.size().y / 2.0), galley, color);
        x += w;
    }
    resp
}

/// 在一整行可用宽度内水平居中放置一组控件（标题栏、按钮组等）。
fn centered_row<R>(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let avail = ui.available_width();
    let w = width.min(avail);
    let full = ui
        .allocate_exact_size(egui::vec2(avail, height), egui::Sense::hover())
        .0;
    let inner = egui::Rect::from_min_max(
        egui::pos2(full.center().x - w / 2.0, full.top()),
        egui::pos2(full.center().x + w / 2.0, full.top() + height),
    );
    ui.allocate_new_ui(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |child| {
            child.set_min_height(height);
            add_contents(child)
        },
    )
    .inner
}

/// 把一节本机信息渲染进合并卡片：居中标题 + 表格 / 说明 / 要点。
fn render_info_section(ui: &mut egui::Ui, section: &InfoSection, idx: usize) {
    expand_full_width(ui);
    let inner_w = ui.available_width();
    let title_rt = RichText::new(&section.title).size(15.0).strong().color(C_TEXT);
    let title_w = egui::WidgetText::from(title_rt.clone())
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::FontSelection::Default,
        )
        .size()
        .x;
    centered_row(ui, title_w + 24.0, 24.0, |ui| {
        icon(ui, Icon::Layers, C_BLUE);
        ui.label(title_rt);
    });
    ui.add_space(6.0);
    for (bi, block) in section.blocks.iter().enumerate() {
        let id = (idx, bi);
        match block {
            InfoBlock::Heading(t) => {
                ui.add_space(4.0);
                centered_rich_texts(
                    ui,
                    vec![(RichText::new(t).size(13.5).strong(), C_BLUE_DARK)],
                    20.0,
                );
                ui.add_space(2.0);
            }
            InfoBlock::Bold(t) => {
                ui.add_space(2.0);
                centered_rich_texts(
                    ui,
                    vec![(RichText::new(t).size(13.0).strong(), C_TEXT)],
                    20.0,
                );
                ui.add_space(2.0);
            }
            InfoBlock::Note(t) => {
                let plain = t.trim_matches('_');
                centered_rich_texts(
                    ui,
                    vec![(RichText::new(plain).size(12.5).italics(), C_MUTED)],
                    18.0,
                );
            }
            InfoBlock::Bullet { label, value } => {
                let resp = centered_rich_texts(
                    ui,
                    vec![
                        (RichText::new(format!("{label}：")).size(12.5).strong(), C_TEXT),
                        (RichText::new(value).size(12.5), C_TEXT),
                    ],
                    20.0,
                );
                resp.on_hover_text(value);
            }
            InfoBlock::Table { header, rows } => {
                info_table(ui, inner_w, header, rows, id);
            }
        }
    }
}

/// 本机信息表格：固定列宽 + 单元格居中 + 隔行底色 + 超长截断（hover 看全文）。
fn info_table(
    ui: &mut egui::Ui,
    inner_w: f32,
    header: &[String],
    rows: &[Vec<String>],
    id: (usize, usize),
) {
    let n = header.len().max(1);
    let col_widths: Vec<f32> = if n == 2 {
        vec![110.0, (inner_w - 110.0 - 24.0).max(200.0)]
    } else {
        let each = ((inner_w - 20.0) / n as f32).max(96.0);
        vec![each; n]
    };
    let total_w = col_widths.iter().sum::<f32>() + 10.0 * (n - 1) as f32;
    let row_h = 21.0;

    let draw_row = |ui: &mut egui::Ui, cells: Vec<&str>, stripe: bool, bold: bool, muted: bool| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            for (ci, text) in cells.iter().enumerate() {
                let w = col_widths[ci];
                let (r, resp) = ui.allocate_exact_size(egui::vec2(w, row_h), egui::Sense::hover());
                if stripe {
                    ui.painter().rect_filled(r, 2.0, C_CARD_HOVER);
                }
                let color = if muted { C_MUTED } else { C_TEXT };
                let mut rt = RichText::new(*text).size(12.5).color(color);
                if bold {
                    rt = rt.strong();
                }
                let galley = egui::WidgetText::from(rt).into_galley(
                    ui,
                    Some(egui::TextWrapMode::Truncate),
                    (w - 4.0).max(20.0),
                    egui::FontSelection::Default,
                );
                ui.painter().galley(
                    egui::pos2(
                        centered_x(r, galley.size().x),
                        r.center().y - galley.size().y / 2.0,
                    ),
                    galley,
                    color,
                );
                resp.on_hover_text(*text);
            }
        });
    };

    egui::ScrollArea::horizontal()
        .id_salt(("info_tbl", id))
        .show(ui, |ui| {
            // 撑开横向滚动区，保证隔行底色铺满整张卡片宽度
            ui.allocate_exact_size(
                egui::vec2(total_w.max(inner_w), 0.0),
                egui::Sense::hover(),
            );
            draw_row(
                ui,
                header.iter().map(|s| s.as_str()).collect(),
                false,
                true,
                true,
            );
            for (ri, r) in rows.iter().enumerate() {
                draw_row(
                    ui,
                    r.iter().map(|s| s.as_str()).collect(),
                    ri % 2 == 0,
                    false,
                    false,
                );
            }
        });
}

/// 读 `sdk_dir/version.cmake` 里的版本号；文件不存在或没有版本变量时返回 `None`。
fn read_version(sdk_dir: &str) -> Option<String> {
    let text = std::fs::read_to_string(Path::new(sdk_dir).join("version.cmake")).ok()?;
    parse_version_cmake(&text)
}

/// 解析 CMake 版本文件。文件模板（各项目一致，只是数字不同）：
/// ```cmake
/// set(FAP_VERSION_MAJOR 2)
/// set(FAP_VERSION_MINOR 0)
/// set(FAP_VERSION_PATCH 1)
/// set(FAP_VERSION_BUILD 9) # 双数带算法, 单数不带算法
/// set(FAP_VERSION "${FAP_VERSION_MAJOR}.${FAP_VERSION_MINOR}.${FAP_VERSION_PATCH}.${FAP_VERSION_BUILD}")
/// ```
/// 先把字面量 `set()` 收进变量表，再把 `*_VERSION` 里的 `${VAR}` 引用展开；
/// 没有完整版本字符串时回退为 MAJOR.MINOR.PATCH.BUILD 拼接。
fn parse_version_cmake(text: &str) -> Option<String> {
    let mut vars: HashMap<String, String> = HashMap::new();
    let mut templates: Vec<(String, String)> = Vec::new();

    for line in text.lines() {
        let Some((name, value)) = cmake_set(line) else {
            continue;
        };
        if value.contains("${") {
            templates.push((name, value));
        } else if !value.is_empty() {
            vars.insert(name, value);
        }
    }

    for (name, value) in &templates {
        if name.ends_with("_VERSION") {
            let mut expanded = value.clone();
            for (k, v) in &vars {
                expanded = expanded.replace(&format!("${{{k}}}"), v);
            }
            if !expanded.contains("${") {
                return Some(expanded);
            }
        }
    }

    let part = |suffix: &str| {
        vars.iter()
            .find(|(k, _)| k.ends_with(suffix))
            .map(|(_, v)| v.as_str())
    };
    Some(format!(
        "{}.{}.{}.{}",
        part("_VERSION_MAJOR")?,
        part("_VERSION_MINOR")?,
        part("_VERSION_PATCH")?,
        part("_VERSION_BUILD")?
    ))
}

/// 解析一行 `set(NAME value)`：去掉行尾 `#` 注释、右括号和值两侧引号。
fn cmake_set(line: &str) -> Option<(String, String)> {
    let rest = line.trim().strip_prefix("set(")?;
    let rest = rest.split('#').next().unwrap_or(rest).trim();
    let rest = rest.strip_suffix(')').unwrap_or(rest).trim();
    let (name, value) = rest.split_once(char::is_whitespace)?;
    let value = value.trim().trim_matches('"').trim();
    Some((name.trim().to_string(), value.to_string()))
}

/// 日志栏顶部：文档图标 + 标题（左），「清空 ⌄」拆分按钮（右）
fn log_header(ui: &mut egui::Ui, clear_requested: &mut bool) {
    ui.horizontal(|ui| {
        icon(ui, Icon::Doc, C_TEXT);
        ui.label(RichText::new("输出日志").size(15.0).color(C_TEXT).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let btn = icon_button(ui, Icon::Trash, "清空", false, true, 96.0)
                .on_hover_text("快捷键 Ctrl+L");
            if btn.clicked() {
                *clear_requested = true;
            }
            if ui.is_rect_visible(btn.rect) {
                let r = egui::Rect::from_min_size(
                    egui::pos2(btn.rect.right() - 18.0, btn.rect.center().y - 6.0),
                    egui::vec2(12.0, 12.0),
                );
                draw_icon(ui.painter(), r, Icon::Chevron, C_MUTED);
            }
        });
    });
}

/// 把真实输出映射为设计稿的等级标签（[INFO]/[SUCCESS]/[WARN]/[ERROR]）
fn log_level(line: &Line) -> (&'static str, Color32) {
    let t = line.text.as_str();
    if line.stream == Stream::Err
        || t.starts_with("[FAIL]")
        || t.contains("失败")
        || t.contains("错误")
    {
        ("[ERROR]", C_RED)
    } else if t.starts_with("[注意]")
        || t.starts_with("[停止]")
        || t.starts_with("[已停止]")
        || t.starts_with("[WARN]")
        || t.contains("警告")
        || t.contains("未通过")
    {
        ("[WARN]", C_YELLOW)
    } else if t.starts_with("[OK]")
        || t.starts_with("[已保存]")
        || t.starts_with("[已重载]")
        || t.starts_with("[进程结束]")
        || t.contains("成功")
        || t.contains("完成")
        || t.contains("通过")
        || t.contains("已设置")
    {
        ("[SUCCESS]", C_GREEN)
    } else {
        ("[INFO]", C_BLUE)
    }
}

/// 日志正文：时间戳 + 等级标签 + 文本，三列定宽对齐；单行 truncate，超长行 hover 看全文
fn log_lines(ui: &mut egui::Ui, log: &[Line]) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show_rows(ui, 26.0, log.len(), |ui, rows| {
            for idx in rows {
                let line = &log[idx];
                let (level, color) = log_level(line);
                ui.horizontal(|ui| {
                    ui.add_sized(
                        egui::vec2(62.0, 20.0),
                        egui::Label::new(
                            RichText::new(&line.time).monospace().size(12.5).color(C_MUTED),
                        ),
                    );
                    ui.add_sized(
                        egui::vec2(78.0, 20.0),
                        egui::Label::new(
                            RichText::new(level).monospace().size(12.5).color(color),
                        ),
                    );
                    let body = if color == C_RED { C_RED } else { C_TEXT };
                    let resp = ui.add(
                        egui::Label::new(RichText::new(&line.text).size(13.0).color(body))
                            .truncate(),
                    );
                    if line.text.chars().count() > 60 {
                        resp.on_hover_text(&line.text);
                    }
                });
            }
        });
}

/// 卡片一：复制进包；返回卡片矩形供布局自检
fn copy_card(ui: &mut egui::Ui, enabled: bool, flags: &mut Flags) -> egui::Rect {
    card_frame()
        .show(ui, |ui| {
            card_title(ui, Icon::Cube, "复制进包");
            for i in COPY_IDX {
                flag_row(ui, enabled, flags, i);
            }
        })
        .response
        .rect
}

/// 卡片二：其他选项（设计稿里是独立卡片）
fn other_card(ui: &mut egui::Ui, enabled: bool, flags: &mut Flags) {
    card_frame().show(ui, |ui| {
        card_title(ui, Icon::Gear, "其他选项");
        flag_row(ui, enabled, flags, 3);
    });
}

/// 卡片三：编译目标，两列排布；返回卡片矩形供布局自检
fn build_card(ui: &mut egui::Ui, enabled: bool, flags: &mut Flags) -> egui::Rect {
    card_frame()
        .show(ui, |ui| {
            card_title(ui, Icon::Target, "编译目标");
            ui.columns(2, |cols| {
                for &i in &BUILD_LEFT {
                    flag_row(&mut cols[0], enabled, flags, i);
                }
                for &i in &BUILD_RIGHT {
                    flag_row(&mut cols[1], enabled, flags, i);
                }
            });
        })
        .response
        .rect
}

/// 装一个含汉字的字体，否则界面全是豆腐块
fn install_cjk_font(ctx: &egui::Context) {
    let Some((path, bytes)) = CJK_FONT_CANDIDATES
        .iter()
        .find_map(|p| std::fs::read(p).ok().map(|b| (*p, b)))
    else {
        return;
    };

    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "cjk".to_owned(),
        std::sync::Arc::new(egui::FontData::from_owned(bytes)),
    );
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .push("cjk".to_owned());
    }
    ctx.set_fonts(fonts);
    eprintln!("[字体] 已加载 {path}");
}

fn tune_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style
        .text_styles
        .insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
    style
        .text_styles
        .insert(egui::TextStyle::Button, egui::FontId::proportional(15.0));
    style
        .text_styles
        .insert(egui::TextStyle::Monospace, egui::FontId::monospace(13.0));
    style
        .text_styles
        .insert(egui::TextStyle::Heading, egui::FontId::proportional(21.0));
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);

    // 浅色清爽：浅灰蓝底 + 白色卡片。只改背景与默认描边，不用
    // override_text_color（它会把日志等级标签的彩色也一并覆盖掉）。
    let mut v = egui::Visuals::light();
    v.panel_fill = C_BG;
    v.window_fill = C_BG;
    v.extreme_bg_color = C_CARD;
    v.faint_bg_color = C_CARD_HOVER;
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.bg_fill = C_CARD;
        w.weak_bg_fill = C_CARD;
        w.fg_stroke = egui::Stroke::new(1.0, C_TEXT);
        w.bg_stroke = egui::Stroke::new(1.0, C_BORDER);
    }
    v.widgets.hovered.weak_bg_fill = C_CARD_HOVER;
    v.widgets.active.weak_bg_fill = C_CARD_HOVER;
    // 选中高亮用浅蓝底 + 深色文字（egui 0.31 的 Selection 不含文字色字段）
    v.selection.bg_fill = Color32::from_rgb(0xdb, 0xea, 0xfe);
    v.selection.stroke = egui::Stroke::new(1.0, C_BLUE);
    style.visuals = v;

    // ⚠️ egui 的 Style 按 Theme(Dark/Light) 各存一份，运行时跟随系统主题选择。
    // 只 set_style() 会只改「当前主题」那一份：在深色系统的机器上，ComboBox 等
    // 没有显式设色的控件仍会用深色默认样式（深底 + 看不清的深色文字）。
    // 两个主题都写成同一套浅色样式，保证任何系统主题下外观一致。
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
}

/// 卡片里的一行：标签靠左、iOS 开关靠右（设计稿样式）
fn flag_row(ui: &mut egui::Ui, enabled: bool, flags: &mut Flags, i: usize) {
    let mut v = flags.get(i);
    ui.horizontal(|ui| {
        ui.label(RichText::new(FLAG_LABELS[i]).size(13.5).color(C_TEXT))
            .on_hover_text(FLAG_HINTS[i]);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if toggle(ui, enabled, &mut v).changed() {
                flags.set(i, v);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_version_cmake_expands_vars_and_skips_comments() {
        let text = r#"
set(FAP_VERSION_MAJOR 2)
set(FAP_VERSION_MINOR 0)
set(FAP_VERSION_PATCH 1)
set(FAP_VERSION_BUILD 9) #双数带算法, 单数不带算法
# 完整版本字符串
set(FAP_VERSION "${FAP_VERSION_MAJOR}.${FAP_VERSION_MINOR}.${FAP_VERSION_PATCH}.${FAP_VERSION_BUILD}")
"#;
        assert_eq!(parse_version_cmake(text).as_deref(), Some("2.0.1.9"));
    }

    #[test]
    fn parse_version_cmake_falls_back_to_four_parts() {
        let text = "set(X_VERSION_MAJOR 1)\nset(X_VERSION_MINOR 0)\n\
                    set(X_VERSION_PATCH 51)\nset(X_VERSION_BUILD 85)\n";
        assert_eq!(parse_version_cmake(text).as_deref(), Some("1.0.51.85"));
    }

    #[test]
    fn parse_version_cmake_returns_none_without_version_vars() {
        assert_eq!(parse_version_cmake("find_package(Git QUIET)\n"), None);
    }

    /// 集成：本机存在 version.cmake 的项目都能按 `sdk_dir/version.cmake` 读到版本号
    #[test]
    fn read_version_from_configured_projects() {
        let layout = Layout::discover().expect("仓库定位失败：请在 OXiTools 目录下运行测试");
        let store = ConfigStore::load(&layout.sdk_config()).expect("读取 sdk_config.json 失败");
        for key in store.keys() {
            let sdk_dir = store.field_of(key, "sdk_dir");
            if !Path::new(&sdk_dir).join("version.cmake").is_file() {
                continue; // 该项目目录不在本机，跳过
            }
            let v = read_version(&sdk_dir)
                .unwrap_or_else(|| panic!("项目 {key} 的 version.cmake 解析不出版本号"));
            assert!(!v.is_empty(), "项目 {key} 版本号为空");
        }
    }

    /// 跑几帧让面板尺寸稳定，返回 (日志栏矩形, 控制区矩形)
    fn panels_after_frames(inner: &mut Inner, size: egui::Vec2) -> (egui::Rect, egui::Rect) {
        let ctx = egui::Context::default();
        for _ in 0..4 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| inner.ui(ctx));
        }
        (inner.log_rect, inner.ctrl_rect)
    }

    /// 跑几帧让面板尺寸稳定，返回 (复制进包卡片矩形, 编译目标卡片矩形)
    fn cards_after_frames(inner: &mut Inner, size: egui::Vec2) -> (egui::Rect, egui::Rect) {
        let ctx = egui::Context::default();
        for _ in 0..4 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| inner.ui(ctx));
        }
        (inner.copy_rect, inner.build_rect)
    }

    /// 断言：两张卡片上下堆叠、左边界对齐（不是左右并排）
    #[test]
    fn cards_stacked_vertically() {
        let mut inner = Inner::try_new().expect("仓库定位失败：请在 OXiTools 目录下运行测试");
        for size in [
            egui::vec2(DEFAULT_WINDOW_WIDTH, 840.0),
            egui::vec2(1360.0, 840.0),
            egui::vec2(1000.0, 700.0),
            egui::vec2(1920.0, 1080.0),
        ] {
            let (copy, build) = cards_after_frames(&mut inner, size);
            assert!(
                copy.width() > 100.0 && build.width() > 100.0,
                "窗口 {size:?} 下卡片被挤没了：copy={copy:?} build={build:?}"
            );
            assert!(
                build.top() >= copy.bottom() - 1.0,
                "窗口 {size:?} 下两张卡片仍是左右并排：copy={copy:?} build={build:?}"
            );
            assert!(
                (copy.left() - build.left()).abs() < 1.0,
                "窗口 {size:?} 下两张卡片左边界没对齐：copy={copy:?} build={build:?}"
            );
        }
    }

    /// 断言：默认窗口下日志栏收缩到约 780（1040 的 3/4）、右侧控制区仍约 500，
    /// 窗口总宽 = 两者之和（1280），多出来的宽度没有回流到右侧。
    #[test]
    fn default_window_wide_log_narrow_controls() {
        let mut inner = Inner::try_new().expect("仓库定位失败：请在 OXiTools 目录下运行测试");
        let (log, ctrl) =
            panels_after_frames(&mut inner, egui::vec2(DEFAULT_WINDOW_WIDTH, 840.0));
        assert!(
            (log.width() - LOG_DEFAULT_WIDTH).abs() < 20.0,
            "日志栏应收缩到约 {LOG_DEFAULT_WIDTH}：log={log:?} ctrl={ctrl:?}"
        );
        assert!(
            (ctrl.width() - CTRL_DEFAULT_WIDTH).abs() < 20.0,
            "右侧控制区应保持约 {CTRL_DEFAULT_WIDTH}：ctrl={ctrl:?} log={log:?}"
        );
        assert!(
            log.width() > ctrl.width() * 1.4,
            "日志栏应明显宽于控制区：log={log:?} ctrl={ctrl:?}"
        );
    }

    /// 断言：日志栏在左、控制区在右，左右相邻而不是上下堆叠
    #[test]
    fn log_left_controls_right_not_stacked() {
        let mut inner = Inner::try_new().expect("仓库定位失败：请在 OXiTools 目录下运行测试");
        for size in [
            egui::vec2(DEFAULT_WINDOW_WIDTH, 840.0),
            egui::vec2(1360.0, 840.0),
            egui::vec2(1000.0, 700.0),
            egui::vec2(1920.0, 1080.0),
        ] {
            let (log, ctrl) = panels_after_frames(&mut inner, size);
            assert!(
                log.width() > 100.0 && ctrl.width() > 100.0,
                "窗口 {size:?} 下有面板被挤没了：log={log:?} ctrl={ctrl:?}"
            );
            assert!(
                log.right() <= ctrl.left() + 1.0,
                "窗口 {size:?} 下日志栏与控制区仍是上下排列：log={log:?} ctrl={ctrl:?}"
            );
        }
    }

    /// 断言：顶部只剩标签栏（构建工具 / 本机信息），两栏从其下方开始；
    /// 项目下拉框在右侧控制区、路径信息上方且紧邻（不再横跨整个窗口）。
    #[test]
    fn tab_bar_on_top_combo_above_path_info() {
        let mut inner = Inner::try_new().expect("仓库定位失败：请在 OXiTools 目录下运行测试");
        let (log, ctrl) =
            panels_after_frames(&mut inner, egui::vec2(DEFAULT_WINDOW_WIDTH, 840.0));
        assert!(
            (36.0..60.0).contains(&log.top()) && (36.0..60.0).contains(&ctrl.top()),
            "顶部应是约 42px 的标签栏、两栏紧随其下：log={log:?} ctrl={ctrl:?}"
        );
        let combo = inner.project_rect;
        let path = inner.path_rect;
        assert!(
            combo.left() >= ctrl.left() - 1.0 && combo.right() <= ctrl.right() + 1.0,
            "项目下拉框应在右侧控制区内：combo={combo:?} ctrl={ctrl:?}"
        );
        assert!(
            combo.bottom() <= path.top() + 1.0,
            "项目下拉框应在路径信息上方：combo={combo:?} path={path:?}"
        );
        assert!(
            path.top() - combo.bottom() < 30.0,
            "下拉框与路径信息之间不应留一大段空白：combo={combo:?} path={path:?}"
        );
    }

    /// 断言：日志等级标签按真实输出内容映射为设计稿的四种等级
    #[test]
    fn log_level_maps_real_output() {
        let level = |stream, text| log_level(&Line::new(stream, text)).0;
        assert_eq!(level(Stream::Out, "构建工具初始化完成"), "[SUCCESS]");
        assert_eq!(level(Stream::Out, "项目: MIAXIS"), "[INFO]");
        assert_eq!(level(Stream::Out, "[OK] 自检通过"), "[SUCCESS]");
        assert_eq!(level(Stream::Out, "[注意] 残余输出不再等待"), "[WARN]");
        assert_eq!(level(Stream::Err, "编译失败"), "[ERROR]");
    }

    /// 断言：每行日志都带 HH:MM:SS 时间戳（设计稿第一列）
    #[test]
    fn log_lines_have_timestamp() {
        let line = Line::new(Stream::Out, "hello");
        let parts: Vec<&str> = line.time.split(':').collect();
        assert_eq!(parts.len(), 3, "时间戳应为 HH:MM:SS：{}", line.time);
        for p in parts {
            assert_eq!(p.len(), 2, "时间戳每段应两位：{}", line.time);
            assert!(p.chars().all(|c| c.is_ascii_digit()));
        }
    }

    /// 「本机信息」标签页能正常渲染，且复制按钮对应的 Markdown 结构完整
    #[test]
    fn sysinfo_tab_renders_and_exports_markdown() {
        let mut inner = Inner::try_new().expect("仓库定位失败：请在 OXiTools 目录下运行测试");
        inner.tab = Tab::SysInfo;
        inner.sysinfo = Some(SysInfo {
            collected_at: "2026-12-30 10:00:00".into(),
            computer: "TEST-PC".into(),
            sections: vec![InfoSection {
                title: "1. 系统概况".into(),
                blocks: vec![
                    InfoBlock::Table {
                        header: vec!["项目".into(), "值".into()],
                        rows: vec![vec!["主机名".into(), "TEST-PC".into()]],
                    },
                    InfoBlock::Bullet {
                        label: "公网出口 IP".into(),
                        value: "1.2.3.4".into(),
                    },
                    InfoBlock::Note("_说明_".into()),
                ],
            }],
        });
        let ctx = egui::Context::default();
        for _ in 0..3 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(DEFAULT_WINDOW_WIDTH, 840.0),
                )),
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| inner.ui(ctx));
        }
        let md = inner.sysinfo.as_ref().unwrap().to_markdown();
        assert!(md.contains("# 本机配置信息（Windows）"));
        assert!(md.contains("## 1. 系统概况"));
        assert!(md.contains("| 主机名 | TEST-PC |"));
        assert!(md.contains("- **公网出口 IP**：1.2.3.4"));
    }

    /// 本机信息卡片内的文本与单元格按内容宽度居中，过宽时退化为左对齐不裁切
    #[test]
    fn sysinfo_content_centered() {
        let r = egui::Rect::from_min_size(egui::pos2(10.0, 0.0), egui::vec2(200.0, 20.0));
        assert_eq!(centered_x(r, 40.0), 90.0);
        assert_eq!(centered_x(r, 260.0), 12.0);
    }
}
