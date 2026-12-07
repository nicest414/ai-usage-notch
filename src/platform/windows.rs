use crate::{
    cache::{self, State},
    model::{AiService, DockSide, remap_selection},
    providers,
    render::{Action, Frame, Renderer},
};
use std::{
    cell::RefCell,
    ffi::c_void,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
};
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{LibraryLoader::GetModuleHandleW, Registry::*},
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

const UPDATED: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
const TRAY_ID: u32 = 1;
const REFRESH: usize = 1;
const HOVER: usize = 2;
const KEYBOARD: usize = 3;
#[derive(Clone, Copy)]
pub struct Monitor {
    rect: RECT,
    work: RECT,
    pub dpi: u32,
}
pub fn enable_dpi() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}
pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn enumerate(
        handle: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> i32 {
        unsafe {
            let mut info: MONITORINFO = zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(handle, &mut info) != 0 {
                let (mut x, mut y) = (96, 96);
                if GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut x, &mut y) < 0 {
                    x = 96;
                }
                (&mut *(data as *mut Vec<Monitor>)).push(Monitor {
                    rect: info.rcMonitor,
                    work: info.rcWork,
                    dpi: x,
                });
            }
            1
        }
    }
    let mut output: Vec<Monitor> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(enumerate),
            &mut output as *mut _ as isize,
        );
    }
    output.sort_by_key(|m| (m.rect.left, m.rect.top));
    output
}
pub fn selected_monitor(state: &State, monitors: &[Monitor]) -> usize {
    state
        .monitor_index
        .filter(|i| *i < monitors.len())
        .unwrap_or(monitors.len().saturating_sub(1))
}
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "AIUsageNotch";

struct RegistryKey(HKEY);
impl Drop for RegistryKey {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}
fn open_run_key(access: REG_SAM_FLAGS) -> Result<RegistryKey, String> {
    let mut key = null_mut();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            wide(RUN_KEY).as_ptr(),
            0,
            access,
            &mut key,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(std::io::Error::from_raw_os_error(status as i32).to_string());
    }
    Ok(RegistryKey(key))
}
fn autostart_command(exe: &std::path::Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::iter::once(b'"' as u16)
        .chain(exe.as_os_str().encode_wide())
        .chain([b'"' as u16, 0])
        .collect()
}
fn is_autostart_enabled() -> bool {
    let Ok(key) = open_run_key(KEY_QUERY_VALUE) else {
        return false;
    };
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let expected = autostart_command(&exe);
    let mut value = vec![0u16; expected.len()];
    let mut bytes = (value.len() * 2) as u32;
    let mut kind = 0;
    let status = unsafe {
        RegQueryValueExW(
            key.0,
            wide(RUN_VALUE).as_ptr(),
            null(),
            &mut kind,
            value.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    status == ERROR_SUCCESS
        && kind == REG_SZ
        && bytes as usize == expected.len() * 2
        && value == expected
}
fn set_autostart_enabled(enabled: bool) -> Result<(), String> {
    let key = open_run_key(KEY_SET_VALUE)?;
    let status = if enabled {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let value = autostart_command(&exe);
        unsafe {
            RegSetValueExW(
                key.0,
                wide(RUN_VALUE).as_ptr(),
                0,
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            )
        }
    } else {
        unsafe { RegDeleteValueW(key.0, wide(RUN_VALUE).as_ptr()) }
    };
    if status == ERROR_SUCCESS || (!enabled && status == ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(std::io::Error::from_raw_os_error(status as i32).to_string())
    }
}

fn tray_icon_pixmap() -> Result<tiny_skia::Pixmap, String> {
    use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};
    let mut pixmap = Pixmap::new(32, 32).ok_or("Cannot allocate tray icon")?;
    let mut paint = Paint::default();
    paint.set_color_rgba8(0x10, 0x13, 0x18, 255);
    let badge = PathBuilder::from_circle(16.0, 16.0, 15.0).ok_or("Invalid badge")?;
    pixmap.fill_path(
        &badge,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    paint.set_color_rgba8(0x1c, 0xd7, 0x60, 255);
    let mut arcs = PathBuilder::new();
    for (start, end) in [(205.0_f32, 335.0_f32), (25.0, 155.0)] {
        for step in 0..=40 {
            let angle = (start + (end - start) * step as f32 / 40.0).to_radians();
            let (x, y) = (16.0 + 10.0 * angle.cos(), 16.0 + 10.0 * angle.sin());
            if step == 0 {
                arcs.move_to(x, y);
            } else {
                arcs.line_to(x, y);
            }
        }
    }
    pixmap.stroke_path(
        &arcs.finish().ok_or("Invalid ring")?,
        &paint,
        &Stroke {
            width: 3.0,
            line_cap: tiny_skia::LineCap::Round,
            ..Stroke::default()
        },
        Transform::identity(),
        None,
    );
    paint.set_color_rgba8(255, 255, 255, 255);
    let mut star = PathBuilder::new();
    star.move_to(16.0, 9.0);
    for (x, y) in [
        (18.0, 14.0),
        (23.0, 16.0),
        (18.0, 18.0),
        (16.0, 23.0),
        (14.0, 18.0),
        (9.0, 16.0),
        (14.0, 14.0),
    ] {
        star.line_to(x, y);
    }
    star.close();
    pixmap.fill_path(
        &star.finish().ok_or("Invalid star")?,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    Ok(pixmap)
}

struct TrayIcon(HICON);
impl TrayIcon {
    fn new() -> Result<Self, String> {
        let pixmap = tray_icon_pixmap()?;
        unsafe {
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = 32;
            info.bmiHeader.biHeight = -32;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let mut bits = null_mut();
            let bitmap =
                CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() {
                return Err("Cannot create tray bitmap".into());
            }
            for (dst, src) in std::slice::from_raw_parts_mut(bits.cast::<u8>(), 32 * 32 * 4)
                .chunks_exact_mut(4)
                .zip(pixmap.data().chunks_exact(4))
            {
                dst.copy_from_slice(&[src[2], src[1], src[0], src[3]]);
            }
            let mask_bits = [0u8; 32 * 4];
            let mask = CreateBitmap(32, 32, 1, 1, mask_bits.as_ptr().cast());
            if mask.is_null() {
                DeleteObject(bitmap);
                return Err("Cannot create tray mask".into());
            }
            let icon_info = ICONINFO {
                fIcon: 1,
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: mask,
                hbmColor: bitmap,
            };
            let icon = CreateIconIndirect(&icon_info);
            DeleteObject(mask);
            DeleteObject(bitmap);
            if icon.is_null() {
                Err("Cannot create tray icon".into())
            } else {
                Ok(Self(icon))
            }
        }
    }
    fn add(&self, hwnd: HWND) {
        let mut nid = tray_data(hwnd);
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = self.0;
        let tip = wide("AI Usage Notch");
        nid.szTip[..tip.len()].copy_from_slice(&tip);
        unsafe {
            Shell_NotifyIconW(NIM_ADD, &nid);
        }
    }
}
impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            DestroyIcon(self.0);
        }
    }
}
fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        ..unsafe { zeroed() }
    }
}
struct App {
    visible: bool,
    tray_icon: TrayIcon,
    taskbar_created: u32,
    adjusting: bool,
    top_offset: f32,
    drag: Option<(i32, f32)>,
    state: State,
    services: Vec<AiService>,
    renderer: Renderer,
    frame: Option<Frame>,
    monitors: Vec<Monitor>,
    monitor: usize,
    selected: Option<usize>,
    pending: Option<usize>,
    pinned: bool,
    tracking: bool,
    scale: f32,
    busy: Arc<AtomicBool>,
    send: Sender<Vec<crate::model::AiUsage>>,
    receive: Receiver<Vec<crate::model::AiUsage>>,
    error: Option<String>,
    escape_down: bool,
}
impl App {
    fn toggle_visible(&mut self, hwnd: HWND) {
        self.visible = !self.visible;
        if !self.visible {
            self.adjusting = false;
            self.drag = None;
            self.selected = None;
            self.pending = None;
            self.pinned = false;
            self.tracking = false;
            unsafe {
                KillTimer(hwnd, HOVER);
                ReleaseCapture();
            }
            self.save();
        }
        self.draw(hwnd);
        unsafe {
            ShowWindow(
                hwnd,
                if self.visible {
                    SW_SHOWNOACTIVATE
                } else {
                    SW_HIDE
                },
            );
        }
    }
    fn save(&mut self) {
        self.state.top_offset = Some(self.top_offset);
        if let Err(e) = self.state.save(&cache::path()) {
            eprintln!("Cache: {e}");
        }
    }
    fn toggle_adjusting(&mut self, hwnd: HWND) {
        self.adjusting = !self.adjusting;
        self.drag = None;
        self.selected = None;
        self.pending = None;
        self.pinned = false;
        unsafe {
            ReleaseCapture();
            KillTimer(hwnd, HOVER);
            if self.adjusting {
                SetForegroundWindow(hwnd);
                SetFocus(hwnd);
            }
        }
        self.draw(hwnd);
        self.save();
    }
    fn apply_bounds(&mut self, hwnd: HWND) {
        if let (Some(m), Some(frame)) = (self.monitors.get(self.monitor), &self.frame) {
            self.top_offset = super::clamp_top_offset(
                self.top_offset,
                (m.work.bottom - m.work.top) as f32 / self.scale,
                frame.pixmap.height() as f32 / self.scale,
            );
            let placement = super::resolve_dock_placement(
                self.top_offset,
                (m.work.bottom - m.work.top) as f32 / self.scale,
                frame.pixmap.height() as f32 / self.scale,
            );
            let y = m.work.top + (placement.window_top * self.scale).round() as i32;
            unsafe {
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    match self.state.side {
                        DockSide::Right => m.rect.right - frame.pixmap.width() as i32,
                        DockSide::Left => m.rect.left,
                    },
                    y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }
    fn refresh(&self, hwnd: HWND) {
        if self.busy.swap(true, Ordering::AcqRel) {
            return;
        }
        let services = self.services.clone();
        let send = self.send.clone();
        let busy = self.busy.clone();
        let window = hwnd as usize;
        std::thread::spawn(move || {
            let result =
                std::panic::catch_unwind(|| services.into_iter().map(providers::fetch).collect())
                    .unwrap_or_default();
            let _ = send.send(result);
            busy.store(false, Ordering::Release);
            unsafe {
                PostMessageW(window as HWND, UPDATED, 0, 0);
            }
        });
    }
    fn redraw(&mut self, hwnd: HWND) -> Result<(), String> {
        let monitor = self
            .monitors
            .get(self.monitor)
            .ok_or("No display monitor")?;
        self.scale = monitor.dpi as f32 / 96.0;
        let usage = self.state.visible(&self.services);
        let work_h = (monitor.work.bottom - monitor.work.top) as f32 / self.scale;
        let win_h = crate::render::height(usage.len());
        self.top_offset = super::clamp_top_offset(self.top_offset, work_h, win_h);
        let placement = super::resolve_dock_placement(self.top_offset, work_h, win_h);
        let frame = self.renderer.render(
            &usage,
            self.state.side,
            self.selected,
            self.pinned,
            self.scale,
            self.adjusting,
            placement.notch_shift_y,
        );
        let width = frame.pixmap.width() as i32;
        let height = frame.pixmap.height() as i32;
        let x = match self.state.side {
            DockSide::Right => monitor.rect.right - width,
            DockSide::Left => monitor.rect.left,
        };
        let y = monitor.work.top + (placement.window_top * self.scale).round() as i32;
        unsafe {
            let screen = GetDC(null_mut());
            if screen.is_null() {
                return Err("GetDC failed".into());
            }
            let dc = CreateCompatibleDC(screen);
            if dc.is_null() {
                ReleaseDC(null_mut(), screen);
                return Err("CreateCompatibleDC failed".into());
            }
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width;
            info.bmiHeader.biHeight = -height;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let mut bits: *mut c_void = null_mut();
            let bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() {
                DeleteDC(dc);
                ReleaseDC(null_mut(), screen);
                return Err("CreateDIBSection failed".into());
            }
            let pixels =
                std::slice::from_raw_parts_mut(bits.cast::<u8>(), frame.pixmap.data().len());
            for (dst, src) in pixels
                .chunks_exact_mut(4)
                .zip(frame.pixmap.data().chunks_exact(4))
            {
                dst.copy_from_slice(&[src[2], src[1], src[0], src[3]]);
            }
            let old = SelectObject(dc, bitmap);
            let dest = POINT { x, y };
            let source = POINT { x: 0, y: 0 };
            let size = SIZE {
                cx: width,
                cy: height,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let ok = UpdateLayeredWindow(
                hwnd, screen, &dest, &size, dc, &source, 0, &blend, ULW_ALPHA,
            );
            let error = if ok == 0 {
                Some(std::io::Error::last_os_error().to_string())
            } else {
                None
            };
            SelectObject(dc, old);
            DeleteObject(bitmap);
            DeleteDC(dc);
            ReleaseDC(null_mut(), screen);
            if let Some(error) = error {
                return Err(error);
            }
        }
        self.frame = Some(frame);
        Ok(())
    }
    fn draw(&mut self, hwnd: HWND) {
        if let Err(e) = self.redraw(hwnd) {
            self.error = Some(e);
            unsafe {
                DestroyWindow(hwnd);
            }
        }
    }
    fn hit(&self, x: f32, y: f32) -> Option<Action> {
        self.frame
            .as_ref()?
            .hits
            .iter()
            .rev()
            .find(|h| h.contains(x, y))
            .map(|h| h.action)
    }
    fn cursor_hit(&self, hwnd: HWND) -> Option<Action> {
        unsafe {
            let mut p: POINT = zeroed();
            if GetCursorPos(&mut p) == 0 || ScreenToClient(hwnd, &mut p) == 0 {
                return None;
            }
            self.hit(p.x as f32 / self.scale, p.y as f32 / self.scale)
        }
    }
    fn placement(&mut self, hwnd: HWND) {
        self.state.monitor_index = Some(self.monitor);
        self.draw(hwnd);
        self.save();
    }
    fn action(&mut self, action: Action, hwnd: HWND) {
        match action {
            Action::Adjust => {
                if !self.visible {
                    self.toggle_visible(hwnd);
                }
                self.toggle_adjusting(hwnd);
            }
            Action::Ring(i) => {
                if self.selected == Some(i) && self.pinned {
                    self.pinned = false;
                } else {
                    self.selected = Some(i);
                    self.pinned = true;
                }
                self.draw(hwnd);
            }
            Action::Refresh => self.refresh(hwnd),
            Action::Side => {
                self.state.side = match self.state.side {
                    DockSide::Left => DockSide::Right,
                    DockSide::Right => DockSide::Left,
                };
                self.placement(hwnd);
            }
            Action::Monitor => {
                self.monitor = (self.monitor + 1) % self.monitors.len();
                self.placement(hwnd);
            }
            Action::Pin => {
                self.pinned = !self.pinned;
                self.draw(hwnd);
            }
            Action::Quit => unsafe {
                DestroyWindow(hwnd);
            },
            Action::Card => {}
        }
    }
}
// Keep the popup menu outside the App borrow: TrackPopupMenu dispatches nested messages.
unsafe fn menu(hwnd: HWND, from_tray: bool) {
    unsafe {
        let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<App>;
        if pointer.is_null() {
            return;
        }
        let (visible, adjusting, multiple_monitors, side) = {
            let Ok(app) = (*pointer).try_borrow() else {
                return;
            };
            (
                app.visible,
                app.adjusting,
                app.monitors.len() > 1,
                app.state.side,
            )
        };
        let popup = CreatePopupMenu();
        if popup.is_null() {
            return;
        }
        for (id, label) in [
            (6, if visible { "Hide Notch" } else { "Show Notch" }),
            (0, ""),
            (1, "Refresh"),
            (
                5,
                if adjusting {
                    "Done Adjusting"
                } else {
                    "Adjust Position"
                },
            ),
            (
                2,
                match side {
                    DockSide::Left => "Switch Side (Right)",
                    DockSide::Right => "Switch Side (Left)",
                },
            ),
            (3, "Switch Monitor"),
        ]
        .into_iter()
        .chain(
            [(0, ""), (7, "Start with Windows"), (0, ""), (4, "Quit")]
                .into_iter()
                .filter(|_| from_tray),
        ) {
            if id == 3 && !multiple_monitors {
                continue;
            }
            let flags = if id == 0 {
                MF_SEPARATOR
            } else if id == 7 && is_autostart_enabled() {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            AppendMenuW(popup, flags, id, wide(label).as_ptr());
        }
        let mut point: POINT = zeroed();
        GetCursorPos(&mut point);
        SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(
            popup,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(popup);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<App>;
        if !pointer.is_null() {
            if id == 7 {
                if let Err(error) = set_autostart_enabled(!is_autostart_enabled()) {
                    eprintln!("Startup: {error}");
                }
                return;
            }
            if id == 6 {
                if let Ok(mut app) = (*pointer).try_borrow_mut() {
                    app.toggle_visible(hwnd);
                }
                return;
            }
            if let Some(action) = match id {
                1 => Some(Action::Refresh),
                2 => Some(Action::Side),
                3 => Some(Action::Monitor),
                4 => Some(Action::Quit),
                5 => Some(Action::Adjust),
                _ => None,
            } {
                if let Ok(mut app) = (*pointer).try_borrow_mut() {
                    app.action(action, hwnd);
                }
            }
        }
    }
}
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if msg == WM_NCCREATE {
            let create = &*(lparam as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
            return 1;
        }
        let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<App>;
        if pointer.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        if msg == WM_RBUTTONUP || (msg == WM_TRAY && lparam as u32 == WM_RBUTTONUP) {
            menu(hwnd, msg == WM_TRAY);
            return 0;
        }
        if msg == WM_NCDESTROY {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        if msg == WM_DESTROY {
            // Destruction can be reentrant while App is mutably borrowed.
            Shell_NotifyIconW(NIM_DELETE, &tray_data(hwnd));
            KillTimer(hwnd, REFRESH);
            KillTimer(hwnd, HOVER);
            KillTimer(hwnd, KEYBOARD);
            PostQuitMessage(0);
            return 0;
        }
        let Ok(mut guard) = (*pointer).try_borrow_mut() else {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        };
        let app = &mut *guard;
        if app.taskbar_created != 0 && msg == app.taskbar_created {
            app.tray_icon.add(hwnd);
            return 0;
        }
        match msg {
            WM_TRAY => {
                if lparam as u32 == WM_LBUTTONUP {
                    app.toggle_visible(hwnd);
                }
                0
            }
            UPDATED => {
                let old = app.state.visible(&app.services);
                while let Ok(updates) = app.receive.try_recv() {
                    app.state.merge(updates);
                }
                let new = app.state.visible(&app.services);
                app.selected = remap_selection(&old, &new, app.selected);
                app.pending = remap_selection(&old, &new, app.pending);
                app.pinned &= app.selected.is_some();
                if old
                    .iter()
                    .map(|u| u.service)
                    .ne(new.iter().map(|u| u.service))
                {
                    KillTimer(hwnd, HOVER);
                    if app.visible && !app.pinned {
                        SetTimer(hwnd, HOVER, 220, None);
                    }
                }
                app.save();
                app.draw(hwnd);
                0
            }
            WM_MOUSEACTIVATE => {
                (if app.adjusting {
                    MA_ACTIVATE
                } else {
                    MA_NOACTIVATE
                }) as isize
            }
            WM_SETCURSOR if app.adjusting => {
                SetCursor(LoadCursorW(null_mut(), IDC_SIZENS));
                1
            }
            WM_LBUTTONDOWN if app.adjusting => {
                let mut p: POINT = zeroed();
                if GetCursorPos(&mut p) != 0 {
                    app.drag = Some((p.y, app.top_offset));
                    SetCapture(hwnd);
                    SetFocus(hwnd);
                }
                0
            }
            WM_MOUSEMOVE => {
                if app.adjusting {
                    SetCursor(LoadCursorW(null_mut(), IDC_SIZENS));
                    if let Some((start_y, start_offset)) = app.drag {
                        let mut p: POINT = zeroed();
                        if GetCursorPos(&mut p) != 0 {
                            app.top_offset = start_offset + (p.y - start_y) as f32 / app.scale;
                            app.apply_bounds(hwnd);
                            app.draw(hwnd);
                        }
                    }
                    return 0;
                }
                if !app.tracking {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut track);
                    app.tracking = true;
                }
                if !app.pinned {
                    let next = match app.cursor_hit(hwnd) {
                        Some(Action::Ring(i)) => Some(i),
                        Some(_) => app.selected,
                        None => None,
                    };
                    if next != app.pending {
                        app.pending = next;
                        SetTimer(hwnd, HOVER, 220, None);
                    }
                }
                0
            }
            WM_MOUSELEAVE => {
                app.tracking = false;
                if !app.pinned && !app.adjusting {
                    app.pending = None;
                    SetTimer(hwnd, HOVER, 220, None);
                }
                0
            }
            WM_LBUTTONUP => {
                if app.adjusting {
                    app.drag = None;
                    ReleaseCapture();
                    app.save();
                    return 0;
                }
                if let Some(action) = app.cursor_hit(hwnd) {
                    app.action(action, hwnd);
                }
                0
            }
            WM_CAPTURECHANGED => {
                if app.drag.take().is_some() {
                    app.save();
                }
                0
            }
            WM_TIMER => {
                match wparam {
                    REFRESH => {
                        app.state.merge(Vec::new());
                        app.draw(hwnd);
                        app.refresh(hwnd);
                    }
                    HOVER => {
                        KillTimer(hwnd, HOVER);
                        if app.visible && !app.pinned && !app.adjusting {
                            let next = match app.cursor_hit(hwnd) {
                                Some(Action::Ring(i)) => Some(i),
                                Some(_) => app.selected,
                                None => None,
                            };
                            app.pending = next;
                            if next != app.selected {
                                app.selected = next;
                                app.draw(hwnd);
                            }
                        }
                    }
                    KEYBOARD => {
                        let down = GetAsyncKeyState(0x1b) < 0;
                        if down
                            && !app.escape_down
                            && app.visible
                            && (app.adjusting || app.cursor_hit(hwnd).is_some())
                        {
                            if app.adjusting {
                                app.toggle_adjusting(hwnd);
                            } else {
                                app.toggle_visible(hwnd);
                            }
                        }
                        app.escape_down = down;
                    }
                    _ => {}
                }
                0
            }
            WM_KEYDOWN if app.adjusting => {
                match wparam as u16 {
                    VK_UP | VK_DOWN => {
                        app.top_offset += if wparam as u16 == VK_UP { -10.0 } else { 10.0 };
                        app.apply_bounds(hwnd);
                        app.draw(hwnd);
                        app.save();
                    }
                    VK_RETURN | VK_ESCAPE => {
                        app.escape_down = GetAsyncKeyState(VK_ESCAPE as i32) < 0;
                        app.toggle_adjusting(hwnd);
                    }
                    _ => {}
                }
                0
            }
            WM_KEYDOWN
                if wparam == VK_ESCAPE as usize
                    && lparam & (1 << 30) == 0
                    && !app.escape_down
                    && app.visible =>
            {
                app.escape_down = true;
                app.toggle_visible(hwnd);
                0
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
                let displays = monitors();
                if !displays.is_empty() {
                    app.monitors = displays;
                    app.monitor = selected_monitor(&app.state, &app.monitors);
                    app.placement(hwnd);
                }
                0
            }
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}
pub fn run(
    state: State,
    services: Vec<AiService>,
    renderer: Renderer,
    open: Option<AiService>,
    adjust: bool,
) -> Result<(), String> {
    let monitors = monitors();
    if monitors.is_empty() {
        return Err("No monitors found".into());
    }
    let monitor = selected_monitor(&state, &monitors);
    let selected = open.and_then(|s| state.visible(&services).iter().position(|u| u.service == s));
    let selected = selected.filter(|_| !adjust);
    let (send, receive) = mpsc::channel();
    let app = Box::new(RefCell::new(App {
        visible: true,
        tray_icon: TrayIcon::new()?,
        taskbar_created: unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) },
        adjusting: adjust,
        top_offset: state.top_offset.unwrap_or(super::DEFAULT_TOP_OFFSET),
        drag: None,
        state,
        services,
        renderer,
        frame: None,
        monitors,
        monitor,
        selected,
        pending: selected,
        pinned: selected.is_some(),
        tracking: false,
        scale: 1.0,
        busy: Arc::new(AtomicBool::new(false)),
        send,
        receive,
        error: None,
        escape_down: false,
    }));
    unsafe {
        let instance = GetModuleHandleW(null());
        let class_name = wide("AIUsageNotchRust");
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: class_name.as_ptr(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..zeroed()
        };
        if RegisterClassW(&class) == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class_name.as_ptr(),
            wide("AI Usage Notch").as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            instance,
            (&*app as *const RefCell<App>).cast_mut().cast(),
        );
        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        if let Err(e) = app.borrow_mut().redraw(hwnd) {
            DestroyWindow(hwnd);
            return Err(e);
        }
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        app.borrow().tray_icon.add(hwnd);
        if adjust {
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
        }
        SetTimer(hwnd, REFRESH, 30000, None);
        SetTimer(hwnd, KEYBOARD, 100, None);
        app.borrow().refresh(hwnd);
        let mut message: MSG = zeroed();
        loop {
            let status = GetMessageW(&mut message, null_mut(), 0, 0);
            if status == 0 {
                break;
            }
            if status < 0 {
                DestroyWindow(hwnd);
                return Err(std::io::Error::last_os_error().to_string());
            }
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        app.borrow_mut().save();
    }
    if let Some(e) = app.borrow_mut().error.take() {
        Err(e)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_icon_has_visible_rgba_pixels_and_transparent_background() {
        let icon = tray_icon_pixmap().unwrap();
        assert_eq!((icon.width(), icon.height()), (32, 32));
        assert_eq!(icon.data().len(), 32 * 32 * 4);
        assert!(icon.data().chunks_exact(4).any(|p| p[3] != 0));
        assert_eq!(&icon.data()[..4], &[0, 0, 0, 0]);
    }

    #[test]
    fn startup_command_quotes_executable_paths() {
        for path in [
            r"C:\Program Files\AI Usage Notch\ai-usage-notch.exe",
            r"C:\apps\ai-usage-notch.exe",
            r"C:\ユーザー\AI Notch\app.exe",
        ] {
            let command = autostart_command(std::path::Path::new(path));
            assert_eq!(command, wide(&format!("\"{path}\"")));
        }
    }
}
