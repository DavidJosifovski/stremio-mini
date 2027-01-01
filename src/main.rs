//! Mini Player for Stremio: turns the real Stremio window into a floating mini player.
#![windows_subsystem = "windows"]
#![allow(unsafe_op_in_unsafe_fn)]

mod geometry;

use geometry::*;
use std::{
    cell::Cell,
    mem::{size_of, zeroed},
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows_sys::{
    core::PCWSTR,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{LibraryLoader::GetModuleHandleW, Threading::*},
        UI::{
            Controls::WM_MOUSELEAVE, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*,
            WindowsAndMessaging::*,
        },
    },
};

const CTL_CLASS: &str = "StremioMiniControl";
const BAR_CLASS: &str = "StremioMiniBar";
const GRIP_CLASS: &str = "StremioMiniGrip";
const MSG_TOGGLE: u32 = WM_APP + 1;
const MSG_TRAY: u32 = WM_APP + 2;
const TIMER: usize = 1;
const HOTKEY: i32 = 1;
const CMD_TOGGLE: usize = 1;
const CMD_RESET: usize = 2;
const CMD_EXIT: usize = 3;
const FRAME: u32 = WS_CAPTION | WS_THICKFRAME | WS_MAXIMIZEBOX | WS_MINIMIZEBOX;

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    Move { dx: i32, dy: i32 },
    Size { dx: i32 },
}

#[derive(Clone, Copy)]
struct App {
    ctl: HWND,
    bar: HWND,
    grip: HWND,
    icon: HICON,
    taskbar_created: u32,
    target: HWND,
    mini: bool,
    rect: Rect,
    has_rect: bool,
    aspect: usize,
    drag: Drag,
    hover: i32,
    old_style: isize,
    old_ex: isize,
    old_rect: RECT,
    old_place: WINDOWPLACEMENT,
}

// App is Copy and never borrowed across a Win32 call, so re-entrant window
// messages can't conflict with each other.
thread_local!(static APP: Cell<App> = Cell::new(unsafe {
    App { drag: Drag::None, hover: -1, ..zeroed_app() }
}));

unsafe fn zeroed_app() -> App {
    App {
        ctl: null_mut(),
        bar: null_mut(),
        grip: null_mut(),
        icon: null_mut(),
        taskbar_created: 0,
        target: null_mut(),
        mini: false,
        rect: Rect::default(),
        has_rect: false,
        aspect: 0,
        drag: Drag::None,
        hover: -1,
        old_style: 0,
        old_ex: 0,
        old_rect: zeroed(),
        old_place: zeroed(),
    }
}

fn app() -> App {
    APP.with(|a| a.get())
}
fn edit(f: impl FnOnce(&mut App)) {
    APP.with(|a| {
        let mut v = a.get();
        f(&mut v);
        a.set(v);
    })
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn from_win(r: &RECT) -> Rect {
    Rect {
        x: r.left,
        y: r.top,
        w: r.right - r.left,
        h: r.bottom - r.top,
    }
}
fn lo(l: LPARAM) -> i32 {
    l as u16 as i16 as i32
}

unsafe fn window_rect(h: HWND) -> Rect {
    let mut r = zeroed();
    GetWindowRect(h, &mut r);
    from_win(&r)
}
unsafe fn cursor() -> POINT {
    let mut p = zeroed();
    GetCursorPos(&mut p);
    p
}
/// (work area, full monitor area, dpi) for the monitor nearest to `r`.
unsafe fn monitor(r: &Rect) -> (Rect, Rect, i32) {
    let wr = RECT {
        left: r.x,
        top: r.y,
        right: r.right(),
        bottom: r.bottom(),
    };
    let m = MonitorFromRect(&wr, MONITOR_DEFAULTTONEAREST);
    let mut mi: MONITORINFO = zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(m, &mut mi);
    let (mut dx, mut dy) = (96, 96);
    GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
    (from_win(&mi.rcWork), from_win(&mi.rcMonitor), dx as i32)
}

// ---------- settings ----------

fn config_path() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_extension("cfg"))
}
fn load_config() {
    let Some(text) = config_path().and_then(|p| std::fs::read_to_string(p).ok()) else {
        return;
    };
    let v: Vec<i32> = text
        .split_whitespace()
        .filter_map(|s| s.parse().ok())
        .collect();
    if let [x, y, w, aspect] = v[..] {
        if (100..=10000).contains(&w) && x.abs() < 100_000 && y.abs() < 100_000 {
            edit(|a| {
                a.rect = Rect {
                    x,
                    y,
                    w,
                    h: w * 9 / 16,
                };
                a.aspect = aspect.rem_euclid(ASPECTS.len() as i32) as usize;
                a.has_rect = true;
            });
        }
    }
}
fn save_config() {
    let a = app();
    if let Some(p) = config_path() {
        let _ = std::fs::write(
            p,
            format!("{} {} {} {}\n", a.rect.x, a.rect.y, a.rect.w, a.aspect),
        );
    }
}

// ---------- finding and changing the Stremio window ----------

unsafe fn is_stremio(h: HWND) -> bool {
    let mut pid = 0;
    GetWindowThreadProcessId(h, &mut pid);
    let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if p.is_null() {
        return false;
    }
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(p, 0, buf.as_mut_ptr(), &mut len);
    CloseHandle(p);
    if ok == 0 {
        return false;
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
    matches!(
        path.rsplit('\\').next(),
        Some("stremio-shell-ng.exe" | "stremio.exe")
    )
}

unsafe extern "system" fn enum_proc(h: HWND, out: LPARAM) -> BOOL {
    let best = &mut *(out as *mut (HWND, i64));
    if IsWindowVisible(h) != 0 && GetWindow(h, GW_OWNER).is_null() && is_stremio(h) {
        let mut wp: WINDOWPLACEMENT = zeroed();
        wp.length = size_of::<WINDOWPLACEMENT>() as u32;
        GetWindowPlacement(h, &mut wp);
        let r = from_win(&wp.rcNormalPosition);
        let area = r.w as i64 * r.h as i64;
        if area > best.1 {
            *best = (h, area);
        }
    }
    1
}
unsafe fn find_stremio() -> HWND {
    let mut best: (HWND, i64) = (null_mut(), 0);
    EnumWindows(Some(enum_proc), &mut best as *mut _ as LPARAM);
    best.0
}

unsafe fn strip_frame(h: HWND) {
    let s = GetWindowLongPtrW(h, GWL_STYLE) as u32;
    // WS_POPUP also lifts the app's normal minimum window size.
    SetWindowLongPtrW(h, GWL_STYLE, ((s & !FRAME) | WS_POPUP) as isize);
}
unsafe fn place_target(a: &App, extra: u32) -> bool {
    let r = a.rect;
    let ok = SetWindowPos(
        a.target,
        HWND_TOPMOST,
        r.x,
        r.y,
        r.w,
        r.h,
        SWP_NOACTIVATE | extra,
    ) != 0;
    // Stremio only refits its web view while painting, and shrinking a
    // borderless window doesn't cause a paint by itself.
    InvalidateRect(a.target, null(), 0);
    ok
}

unsafe fn enter() {
    let t = find_stremio();
    if t.is_null() {
        return notify("Open Stremio first, then press Ctrl+Alt+P.");
    }
    if IsIconic(t) != 0 {
        ShowWindow(t, SW_RESTORE);
    }
    let mut wp: WINDOWPLACEMENT = zeroed();
    wp.length = size_of::<WINDOWPLACEMENT>() as u32;
    GetWindowPlacement(t, &mut wp);
    let mut old: RECT = zeroed();
    GetWindowRect(t, &mut old);
    edit(|a| {
        a.target = t;
        a.old_place = wp;
        a.old_rect = old;
        a.old_style = GetWindowLongPtrW(t, GWL_STYLE);
        a.old_ex = GetWindowLongPtrW(t, GWL_EXSTYLE);
    });
    let style = app().old_style as u32;
    let full = from_win(&old).covers(&monitor(&from_win(&old)).1);
    if style & WS_POPUP != 0 && style & WS_CAPTION != WS_CAPTION && (!full || IsZoomed(t) != 0) {
        // Left borderless by a companion that was killed: go back to a normal window.
        let (work, _, dpi) = monitor(&from_win(&old));
        let (w, h) = ((1280 * dpi / 96).min(work.w), (800 * dpi / 96).min(work.h));
        let (x, y) = (work.x + (work.w - w) / 2, work.y + (work.h - h) / 2);
        edit(|a| {
            a.old_style = ((style & !(WS_POPUP | WS_MAXIMIZE)) | FRAME) as isize;
            a.old_ex &= !(WS_EX_TOPMOST as isize);
            a.old_rect = RECT {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            };
        });
    }
    if IsZoomed(t) != 0 {
        ShowWindow(t, SW_RESTORE);
    }

    let a = app();
    let (work, _, dpi) = monitor(&if a.has_rect { a.rect } else { from_win(&old) });
    let rect = if a.has_rect {
        let (w, h) = size_for(a.rect.w, a.aspect, 240 * dpi / 96, &work);
        keep_inside(Rect { w, h, ..a.rect }, &work)
    } else {
        let (w, h) = size_for(480 * dpi / 96, a.aspect, 240 * dpi / 96, &work);
        let gap = 16 * dpi / 96;
        Rect {
            x: work.right() - w - gap,
            y: work.bottom() - h - gap,
            w,
            h,
        }
    };
    edit(|a| {
        a.rect = rect;
        a.has_rect = true;
        a.mini = true;
        a.drag = Drag::None;
    });
    strip_frame(t);
    if !place_target(&app(), SWP_FRAMECHANGED | SWP_SHOWWINDOW) {
        leave();
        return notify("Windows blocked the change. If Stremio runs as administrator, run this as administrator too.");
    }
    SetTimer(a.ctl, TIMER, 100, None);
}

unsafe fn leave() {
    let a = app();
    KillTimer(a.ctl, TIMER);
    edit(|a| {
        a.mini = false;
        a.drag = Drag::None;
    });
    hide_controls();
    if IsWindow(a.target) == 0 {
        return;
    }
    SetWindowLongPtrW(a.target, GWL_STYLE, a.old_style & !(WS_MAXIMIZE as isize));
    let z = if a.old_ex as u32 & WS_EX_TOPMOST != 0 {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    let r = from_win(&a.old_rect);
    if a.old_style as u32 & WS_MAXIMIZE != 0 {
        SetWindowPos(
            a.target,
            z,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED,
        );
        SetWindowPlacement(a.target, &a.old_place);
    } else {
        SetWindowPos(a.target, z, r.x, r.y, r.w, r.h, SWP_FRAMECHANGED);
    }
    InvalidateRect(a.target, null(), 0);
}

/// True while Stremio has itself gone full screen from the mini player.
unsafe fn is_fullscreen(a: &App) -> bool {
    let r = window_rect(a.target);
    r.covers(&monitor(&r).1)
}

unsafe fn toggle() {
    let a = app();
    if a.mini && IsWindow(a.target) != 0 {
        if is_fullscreen(&a) {
            return notify("Leave full screen first, then press Ctrl+Alt+P.");
        }
        leave();
    } else {
        enter();
    }
}

unsafe fn tick() {
    let a = app();
    if !a.mini || a.drag != Drag::None {
        return;
    }
    if IsWindow(a.target) == 0 {
        return leave();
    }
    if IsIconic(a.target) != 0 || IsWindowVisible(a.target) == 0 || is_fullscreen(&a) {
        return hide_controls();
    }
    // Stremio may restore its own frame or size (for example after full screen).
    let framed = GetWindowLongPtrW(a.target, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION;
    let on_top = GetWindowLongPtrW(a.target, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0;
    if framed {
        strip_frame(a.target);
    }
    if framed || !on_top || window_rect(a.target) != a.rect {
        place_target(&a, SWP_FRAMECHANGED);
    }
    let p = cursor();
    if a.rect.contains(p.x, p.y) {
        show_controls();
    } else {
        hide_controls();
    }
}

// ---------- hover controls ----------

unsafe fn show_controls() {
    let a = app();
    let dpi = monitor(&a.rect).2;
    let (h, g) = (34 * dpi / 96, 18 * dpi / 96);
    let f = SWP_NOACTIVATE | SWP_SHOWWINDOW;
    SetWindowPos(a.bar, HWND_TOPMOST, a.rect.x, a.rect.y, a.rect.w, h, f);
    SetWindowPos(
        a.grip,
        HWND_TOPMOST,
        a.rect.right() - g,
        a.rect.bottom() - g,
        g,
        g,
        f,
    );
}
unsafe fn hide_controls() {
    let a = app();
    ShowWindow(a.bar, SW_HIDE);
    ShowWindow(a.grip, SW_HIDE);
}

unsafe fn set_width(width: i32, aspect: usize) {
    let a = app();
    let (work, _, dpi) = monitor(&a.rect);
    edit(|s| {
        s.aspect = aspect % ASPECTS.len();
        s.rect = resize_anchored(a.rect, width, aspect, 240 * dpi / 96, &work);
    });
    place_target(&app(), 0);
    show_controls();
    save_config();
}
unsafe fn step_size(dir: i32) {
    let a = app();
    set_width(a.rect.w + dir * (a.rect.w / 8).max(16), a.aspect);
}

/// Buttons from left to right: aspect, smaller, larger, back to normal.
unsafe fn button_rect(bar: HWND, i: i32) -> RECT {
    let mut c: RECT = zeroed();
    GetClientRect(bar, &mut c);
    let b = c.bottom;
    let right = c.right - (3 - i) * b;
    RECT {
        left: if i == 0 { right - b * 3 / 2 } else { right - b },
        top: 0,
        right,
        bottom: b,
    }
}
unsafe fn hit_button(bar: HWND, x: i32) -> i32 {
    (0..4)
        .find(|&i| {
            let r = button_rect(bar, i);
            x >= r.left && x < r.right
        })
        .unwrap_or(-1)
}

unsafe fn paint_bar(h: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(h, &mut ps);
    let a = app();
    let mut c: RECT = zeroed();
    GetClientRect(h, &mut c);
    let fill = |r: &RECT, color: COLORREF| {
        let b = CreateSolidBrush(color);
        FillRect(dc, r, b);
        DeleteObject(b);
    };
    fill(&c, 0x0022_1816);
    SetBkMode(dc, TRANSPARENT as _);
    SetTextColor(dc, 0x00FF_FFFF);
    let font = |face: &str, px: i32| {
        CreateFontW(
            -px,
            0,
            0,
            0,
            FW_NORMAL as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as _,
            0,
            0,
            CLEARTYPE_QUALITY as _,
            0,
            wide(face).as_ptr(),
        )
    };
    let text = font("Segoe UI", c.bottom * 38 / 100);
    let icons = font("Segoe MDL2 Assets", c.bottom * 38 / 100);
    let old = SelectObject(dc, text);
    let flags = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
    let mut left = RECT {
        left: c.bottom / 3,
        right: button_rect(h, 0).left,
        ..c
    };
    DrawTextW(
        dc,
        wide("Drag to move").as_ptr(),
        -1,
        &mut left,
        flags | DT_END_ELLIPSIS,
    );
    for (i, label) in [ASPECTS[a.aspect].2, "\u{E738}", "\u{E710}", "\u{E73F}"]
        .iter()
        .enumerate()
    {
        let mut r = button_rect(h, i as i32);
        if a.hover == i as i32 {
            fill(&r, 0x00C4_5A7B);
        }
        SelectObject(dc, if i == 0 { text } else { icons });
        DrawTextW(dc, wide(label).as_ptr(), -1, &mut r, flags | DT_CENTER);
    }
    SelectObject(dc, old);
    DeleteObject(text);
    DeleteObject(icons);
    EndPaint(h, &ps);
}

unsafe fn paint_grip(h: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(h, &mut ps);
    let mut c: RECT = zeroed();
    GetClientRect(h, &mut c);
    let bg = CreateSolidBrush(0x0022_1816);
    FillRect(dc, &c, bg);
    DeleteObject(bg);
    let pen = CreatePen(PS_SOLID, (c.right / 14).max(1), 0x00FF_FFFF);
    let old = SelectObject(dc, pen);
    for k in [4, 8, 12] {
        let o = c.right * k / 18;
        MoveToEx(dc, c.right - 2, c.bottom - o, null_mut());
        LineTo(dc, c.right - o, c.bottom - 2);
    }
    SelectObject(dc, old);
    DeleteObject(pen);
    EndPaint(h, &ps);
}

unsafe fn drag_update() {
    let a = app();
    let p = cursor();
    let rect = match a.drag {
        Drag::None => return,
        Drag::Move { dx, dy } => {
            let r = Rect {
                x: p.x - dx,
                y: p.y - dy,
                ..a.rect
            };
            let (work, _, dpi) = monitor(&r);
            snap(r, &work, 16 * dpi / 96)
        }
        Drag::Size { dx } => {
            let (work, _, dpi) = monitor(&a.rect);
            let room = Rect {
                w: work.right() - a.rect.x,
                h: work.bottom() - a.rect.y,
                ..a.rect
            };
            let (w, h) = size_for(p.x + dx - a.rect.x, a.aspect, 240 * dpi / 96, &room);
            Rect { w, h, ..a.rect }
        }
    };
    if rect != a.rect {
        edit(|s| s.rect = rect);
        // Resizes must finish before the repaint; plain moves needn't wait.
        let resized = (rect.w, rect.h) != (a.rect.w, a.rect.h);
        place_target(&app(), if resized { 0 } else { SWP_ASYNCWINDOWPOS });
        show_controls();
    }
}
unsafe fn drag_end() {
    let a = app();
    if a.drag == Drag::None {
        return;
    }
    // Clear first: ReleaseCapture re-enters through WM_CAPTURECHANGED.
    edit(|s| s.drag = Drag::None);
    ReleaseCapture();
    let (work, _, dpi) = monitor(&a.rect);
    let (w, h) = size_for(a.rect.w, a.aspect, 240 * dpi / 96, &work);
    edit(|s| s.rect = keep_inside(Rect { w, h, ..a.rect }, &work));
    place_target(&app(), 0);
    show_controls();
    save_config();
}

unsafe extern "system" fn controls_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let a = app();
    let is_bar = h == a.bar;
    match m {
        WM_PAINT => {
            if is_bar {
                paint_bar(h)
            } else {
                paint_grip(h)
            }
            return 0;
        }
        WM_ERASEBKGND => return 1,
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_LBUTTONDOWN => {
            let b = if is_bar { hit_button(h, lo(l)) } else { -1 };
            match b {
                0 => set_width(a.rect.w, a.aspect + 1),
                1 => step_size(-1),
                2 => step_size(1),
                3 => {
                    leave();
                    return 0;
                }
                _ => {
                    let p = cursor();
                    edit(|s| {
                        s.drag = if is_bar {
                            Drag::Move {
                                dx: p.x - a.rect.x,
                                dy: p.y - a.rect.y,
                            }
                        } else {
                            Drag::Size {
                                dx: a.rect.right() - p.x,
                            }
                        }
                    });
                    SetCapture(h);
                }
            }
            InvalidateRect(h, null(), 0);
            return 0;
        }
        WM_MOUSEMOVE => {
            if a.drag != Drag::None {
                drag_update();
            } else if is_bar {
                let b = hit_button(h, lo(l));
                if b != a.hover {
                    edit(|s| s.hover = b);
                    InvalidateRect(h, null(), 0);
                }
                let mut t = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut t);
            }
            return 0;
        }
        WM_MOUSELEAVE => {
            edit(|s| s.hover = -1);
            InvalidateRect(h, null(), 0);
            return 0;
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            drag_end();
            return 0;
        }
        WM_MOUSEWHEEL => {
            step_size(if (w >> 16) as u16 as i16 > 0 { 1 } else { -1 });
            return 0;
        }
        WM_SIZE => {
            InvalidateRect(h, null(), 0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, w, l)
}

// ---------- tray ----------

unsafe fn tray_data() -> NOTIFYICONDATAW {
    let mut n: NOTIFYICONDATAW = zeroed();
    n.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    n.hWnd = app().ctl;
    n.uID = 1;
    n
}
fn copy_text(dst: &mut [u16], s: &str) {
    let end = dst.len() - 1;
    for (d, c) in dst[..end].iter_mut().zip(s.encode_utf16()) {
        *d = c;
    }
}
unsafe fn add_tray() {
    let mut n = tray_data();
    n.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    n.uCallbackMessage = MSG_TRAY;
    n.hIcon = app().icon;
    copy_text(&mut n.szTip, "Mini Player for Stremio (Ctrl+Alt+P)");
    Shell_NotifyIconW(NIM_ADD, &n);
}
unsafe fn notify(s: &str) {
    let mut n = tray_data();
    n.uFlags = NIF_INFO;
    copy_text(&mut n.szInfoTitle, "Mini Player for Stremio");
    copy_text(&mut n.szInfo, s);
    Shell_NotifyIconW(NIM_MODIFY, &n);
}
unsafe fn tray_menu(h: HWND) {
    let m = CreatePopupMenu();
    let first = if app().mini {
        "Back to normal window\tCtrl+Alt+P"
    } else {
        "Mini player\tCtrl+Alt+P"
    };
    AppendMenuW(m, MF_STRING, CMD_TOGGLE, wide(first).as_ptr());
    AppendMenuW(
        m,
        MF_STRING,
        CMD_RESET,
        wide("Reset size and position").as_ptr(),
    );
    AppendMenuW(m, MF_SEPARATOR, 0, null());
    AppendMenuW(m, MF_STRING, CMD_EXIT, wide("Exit").as_ptr());
    let p = cursor();
    SetForegroundWindow(h);
    TrackPopupMenu(m, TPM_RIGHTBUTTON, p.x, p.y, 0, h, null());
    DestroyMenu(m);
}

/// Draw the tray icon in code: a screen outline with a small filled window.
unsafe fn make_icon(inst: HINSTANCE) -> HICON {
    let mut px = [0u8; 32 * 32 * 4];
    for y in 0..32usize {
        for x in 0..32usize {
            let outer = (1..31).contains(&x) && (4..28).contains(&y);
            let inner = (4..28).contains(&x) && (7..25).contains(&y);
            let small = (15..26).contains(&x) && (15..23).contains(&y);
            if (outer && !inner) || small {
                let c = if small {
                    [0xF0, 0x6A, 0x8C, 255]
                } else {
                    [255; 4]
                };
                px[(y * 32 + x) * 4..][..4].copy_from_slice(&c);
            }
        }
    }
    let mask = [0u8; 32 * 4];
    CreateIcon(inst, 32, 32, 1, 32, mask.as_ptr(), px.as_ptr())
}

unsafe extern "system" fn ctl_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_HOTKEY | MSG_TOGGLE => toggle(),
        WM_TIMER => tick(),
        MSG_TRAY => match l as u32 {
            WM_LBUTTONUP => toggle(),
            WM_RBUTTONUP => tray_menu(h),
            _ => {}
        },
        WM_COMMAND => match w & 0xFFFF {
            CMD_TOGGLE => toggle(),
            CMD_RESET => {
                let was = app().mini;
                if was {
                    leave();
                }
                edit(|a| {
                    a.has_rect = false;
                    a.aspect = 0;
                });
                if let Some(p) = config_path() {
                    let _ = std::fs::remove_file(p);
                }
                if was {
                    enter();
                }
            }
            CMD_EXIT => {
                DestroyWindow(h);
            }
            _ => {}
        },
        WM_ENDSESSION if w != 0 && app().mini => leave(),
        WM_DESTROY => {
            if app().mini {
                leave();
            }
            Shell_NotifyIconW(NIM_DELETE, &tray_data());
            PostQuitMessage(0);
        }
        _ => {
            if m != 0 && m == app().taskbar_created {
                add_tray();
            }
            return DefWindowProcW(h, m, w, l);
        }
    }
    0
}

unsafe fn make_window(inst: HINSTANCE, class: &str, proc_: WNDPROC, cur: PCWSTR, ex: u32) -> HWND {
    let name = wide(class);
    let mut wc: WNDCLASSW = zeroed();
    wc.lpfnWndProc = proc_;
    wc.hInstance = inst;
    wc.lpszClassName = name.as_ptr();
    wc.hCursor = LoadCursorW(null_mut(), cur);
    RegisterClassW(&wc);
    CreateWindowExW(
        ex,
        name.as_ptr(),
        name.as_ptr(),
        WS_POPUP,
        0,
        0,
        0,
        0,
        null_mut(),
        null_mut(),
        inst,
        null(),
    )
}

fn main() {
    unsafe {
        // Starting it again toggles the copy that is already running.
        let running = FindWindowW(wide(CTL_CLASS).as_ptr(), null());
        if !running.is_null() {
            PostMessageW(running, MSG_TOGGLE, 0, 0);
            return;
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let inst = GetModuleHandleW(null());
        load_config();

        let ctl = make_window(inst, CTL_CLASS, Some(ctl_proc), IDC_ARROW, WS_EX_TOOLWINDOW);
        let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
        let bar = make_window(inst, BAR_CLASS, Some(controls_proc), IDC_SIZEALL, ex);
        let grip = make_window(inst, GRIP_CLASS, Some(controls_proc), IDC_SIZENWSE, ex);
        if ctl.is_null() || bar.is_null() || grip.is_null() {
            return;
        }
        SetLayeredWindowAttributes(bar, 0, 225, LWA_ALPHA);
        SetLayeredWindowAttributes(grip, 0, 200, LWA_ALPHA);
        edit(|a| {
            a.ctl = ctl;
            a.bar = bar;
            a.grip = grip;
            a.icon = make_icon(inst);
            a.taskbar_created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        });
        add_tray();
        if RegisterHotKey(
            ctl,
            HOTKEY,
            MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
            'P' as u32,
        ) == 0
        {
            notify("Ctrl+Alt+P is used by another app. Click this tray icon instead.");
        } else {
            notify("Ready. Press Ctrl+Alt+P to shrink Stremio.");
        }

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
