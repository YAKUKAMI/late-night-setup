//! Windows on the desktop, below every app, and what covers them.
use std::cell::RefCell;
use std::mem::size_of;
use windows::core::{w, Result, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_LEFT, VK_RIGHT, VK_SPACE};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::media::Command;

const CLASS: PCWSTR = w!("LateNightWindow");
/// Windows leaving less than this share of the screen free count as covering it, so a dock or a
/// menu bar above a maximized app does not keep the show running.
const FREE_SHARE: f32 = 0.05;

/// What the user does in the full-screen player.
pub enum Input {
    Move([f32; 2]),
    Click([f32; 2]),
    Command(Command),
    Close,
}

thread_local! {
    static INPUTS: RefCell<Vec<Input>> = const { RefCell::new(vec![]) };
}

pub fn take_inputs() -> Vec<Input> {
    INPUTS.take()
}

unsafe extern "system" fn handle(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let at = || [lparam.0 as i16 as f32, (lparam.0 >> 16) as i16 as f32];
    let input = match message {
        WM_MOUSEMOVE => Input::Move(at()),
        WM_LBUTTONUP => Input::Click(at()),
        WM_KEYDOWN if wparam.0 == VK_ESCAPE.0 as usize => Input::Close,
        WM_KEYDOWN if wparam.0 == VK_SPACE.0 as usize => Input::Command(Command::Toggle),
        WM_KEYDOWN if wparam.0 == VK_LEFT.0 as usize => Input::Command(Command::Previous),
        WM_KEYDOWN if wparam.0 == VK_RIGHT.0 as usize => Input::Command(Command::Next),
        WM_CLOSE => Input::Close,
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    };
    INPUTS.with_borrow_mut(|inputs| inputs.push(input));
    LRESULT(0)
}

/// Size of the primary screen, whose corner is at 0,0.
pub fn screen_size() -> (i32, i32) {
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}

fn create(ex_style: WINDOW_EX_STYLE, style: WINDOW_STYLE, parent: Option<HWND>) -> Result<HWND> {
    let (width, height) = screen_size();
    unsafe {
        let module = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(handle),
            hInstance: module.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS,
            ..Default::default()
        };
        // Fails harmlessly when the class exists already.
        RegisterClassW(&class);
        let ex_style = ex_style | WS_EX_NOREDIRECTIONBITMAP;
        CreateWindowExW(ex_style, CLASS, w!("Late Night Setup"), style, 0, 0, width, height, parent, None, Some(module.into()), None)
    }
}

/// The desktop's own window. There is none while Explorer restarts.
fn desktop() -> Option<HWND> {
    let window = unsafe { GetShellWindow() };
    (!window.is_invalid()).then_some(window)
}

/// The window with the desktop icons, if the desktop holds it directly. Some versions of Windows do not.
fn icons() -> Option<HWND> {
    unsafe { FindWindowExW(Some(desktop()?), None, w!("SHELLDLL_DefView"), None).ok() }
}

/// Makes the see-through window for the show. Clicks go to whatever is behind it.
/// Being owned by the desktop keeps it visible while Win+D raises the desktop.
pub fn create_overlay() -> Option<HWND> {
    let ex_style = WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
    let window = create(ex_style, WS_POPUP, Some(desktop()?)).ok()?;
    unsafe {
        let _ = SetLayeredWindowAttributes(window, Default::default(), 255, LWA_ALPHA);
        place_overlay(window, false);
        let _: BOOL = ShowWindow(window, SW_SHOWNOACTIVATE);
    }
    Some(window)
}

/// Makes the wallpaper window. It is part of the desktop where the icons are too, so that it can lie behind them.
pub fn create_backdrop() -> Option<HWND> {
    let window = match icons() {
        Some(_) => create(WS_EX_NOACTIVATE, WS_CHILD, desktop()),
        None => create(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, WS_POPUP, desktop()),
    };
    let window = window.ok()?;
    place_backdrop(window);
    let _: BOOL = unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
    Some(window)
}

pub fn create_player() -> Option<HWND> {
    let window = create(WS_EX_APPWINDOW, WS_POPUP, None).ok()?;
    unsafe {
        let _: BOOL = ShowWindow(window, SW_SHOW);
        let _ = SetForegroundWindow(window);
    }
    Some(window)
}

pub fn close(window: HWND) {
    let _ = unsafe { DestroyWindow(window) };
}

/// Windows closes the overlay and the wallpaper along with the desktop when Explorer restarts.
pub fn exists(window: HWND) -> bool {
    unsafe { IsWindow(Some(window)).as_bool() }
}

pub fn is_foreground(window: HWND) -> bool {
    unsafe { GetForegroundWindow() == window }
}

/// Keeps the overlay directly above the desktop, below every app, or above the full-screen player.
/// Win+D reorders windows, so this is repeated.
pub fn place_overlay(window: HWND, above_player: bool) {
    let above = if above_player { Some(HWND_TOPMOST) } else { desktop().and_then(|desktop| unsafe { GetWindow(desktop, GW_HWNDPREV).ok() }) };
    let (width, height) = screen_size();
    let order = if above == Some(window) { SWP_NOZORDER } else { SET_WINDOW_POS_FLAGS(0) };
    let _ = unsafe { SetWindowPos(window, above, 0, 0, width, height, SWP_NOACTIVATE | SWP_NOSENDCHANGING | order) };
}

/// Keeps the wallpaper behind the icons.
pub fn place_backdrop(window: HWND) {
    let (width, height) = screen_size();
    let (Some(desktop), Some(icons)) = (desktop(), icons()) else {
        // Stay at the bottom, so the window never covers an app.
        let _ = unsafe { SetWindowPos(window, Some(HWND_BOTTOM), 0, 0, width, height, SWP_NOACTIVATE) };
        return;
    };
    unsafe {
        // Child positions count from the corner of the whole desktop, which is not 0,0 with a screen on the left.
        let mut area = RECT::default();
        let _ = GetWindowRect(desktop, &mut area);
        let behind = GetWindow(window, GW_HWNDPREV).ok() == Some(icons);
        let order = if behind { SWP_NOZORDER } else { SET_WINDOW_POS_FLAGS(0) };
        let _ = SetWindowPos(window, Some(icons), -area.left, -area.top, width, height, SWP_NOACTIVATE | order);
    }
}

/// True while the wallpaper window is the kind that the desktop's current layout needs.
pub fn backdrop_fits(window: HWND) -> bool {
    let child = unsafe { GetWindowLongPtrW(window, GWL_STYLE) } as u32 & WS_CHILD.0 != 0;
    child == icons().is_some()
}

/// Whether apps hide practically the whole screen, so that nothing needs to be drawn.
pub fn is_covered() -> bool {
    let mut windows: Vec<RECT> = vec![];
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&mut windows as *mut Vec<RECT> as isize)) };
    free_share(&windows, screen_size()) < FREE_SHARE
}

unsafe extern "system" fn collect(window: HWND, windows: LPARAM) -> BOOL {
    if let Some(area) = opaque_area(window) {
        unsafe { (*(windows.0 as *mut Vec<RECT>)).push(area) };
    }
    true.into()
}

/// The area of a window that hides what is behind it, or none for see-through and hidden windows.
fn opaque_area(window: HWND) -> Option<RECT> {
    unsafe {
        if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() {
            return None;
        }
        let mut name = [0; 32];
        let length = GetClassNameW(window, &mut name) as usize;
        let name = String::from_utf16_lossy(&name[..length]);
        if ["Progman", "WorkerW"].contains(&name.as_str()) {
            return None;
        }
        let style = WINDOW_EX_STYLE(GetWindowLongPtrW(window, GWL_EXSTYLE) as u32);
        // Overlays of other programs are often as large as the screen, yet almost empty.
        if style.contains(WS_EX_TRANSPARENT) || (style.contains(WS_EX_NOREDIRECTIONBITMAP) && style.contains(WS_EX_TOOLWINDOW)) {
            return None;
        }
        if style.contains(WS_EX_LAYERED) {
            let (mut alpha, mut flags) = (0, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
            GetLayeredWindowAttributes(window, None, Some(&mut alpha), Some(&mut flags)).ok()?;
            if flags != LWA_ALPHA || alpha < 255 {
                return None;
            }
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), size_of::<u32>() as u32);
        if cloaked != 0 {
            return None;
        }
        let mut area = RECT::default();
        DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, (&mut area as *mut RECT).cast(), size_of::<RECT>() as u32).ok()?;
        Some(area)
    }
}

/// Estimates how much of the screen no window hides, by looking at evenly spread points.
fn free_share(windows: &[RECT], (width, height): (i32, i32)) -> f32 {
    const POINTS: (i32, i32) = (64, 36);
    let hidden = |x: i32, y: i32| windows.iter().any(|w| (w.left..w.right).contains(&x) && (w.top..w.bottom).contains(&y));
    let free = (0..POINTS.0 * POINTS.1)
        .filter(|i| !hidden((2 * (i % POINTS.0) + 1) * width / POINTS.0 / 2, (2 * (i / POINTS.0) + 1) * height / POINTS.1 / 2))
        .count();
    free as f32 / (POINTS.0 * POINTS.1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn overlapping_windows_cover_the_screen_together() {
        const SCREEN: (i32, i32) = (1920, 1080);
        assert_eq!(free_share(&[], SCREEN), 1.0);
        assert_eq!(free_share(&[window(0, 0, 1920, 1080)], SCREEN), 0.0);
        assert_eq!(free_share(&[window(-10, 0, 1000, 1080), window(900, 0, 1920, 1080)], SCREEN), 0.0);
        assert_eq!(free_share(&[window(0, 0, 960, 1080), window(0, 0, 960, 1080)], SCREEN), 0.5);
        // A maximized app below a menu bar covers it; one beside a wide gap does not.
        assert!(free_share(&[window(0, 25, 1920, 1080)], SCREEN) < FREE_SHARE);
        assert!(free_share(&[window(0, 0, 1700, 1080)], SCREEN) > FREE_SHARE);
        // A window on another screen covers nothing here.
        assert_eq!(free_share(&[window(1920, 0, 3840, 1080)], SCREEN), 1.0);
    }
}
