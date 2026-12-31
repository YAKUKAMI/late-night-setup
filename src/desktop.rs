//! Windows that live on the desktop, below every app.
use windows::core::{w, Result, BOOL};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

unsafe extern "system" fn handle(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// Size of the primary screen, whose corner is at 0,0.
pub fn screen_size() -> (i32, i32) {
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}

/// Makes the see-through window for the show. Clicks go to whatever is behind it.
pub fn create_overlay() -> Result<HWND> {
    let (width, height) = screen_size();
    unsafe {
        let module = GetModuleHandleW(None)?;
        let class = WNDCLASSW { lpfnWndProc: Some(handle), hInstance: module.into(), lpszClassName: w!("LateNightOverlay"), ..Default::default() };
        RegisterClassW(&class);
        let style = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        let window = CreateWindowExW(
            style,
            class.lpszClassName,
            w!("Late Night Setup"),
            WS_POPUP,
            0,
            0,
            width,
            height,
            Some(GetShellWindow()),
            None,
            Some(module.into()),
            None,
        )?;
        SetLayeredWindowAttributes(window, Default::default(), 255, LWA_ALPHA)?;
        place_overlay(window);
        let _: BOOL = ShowWindow(window, SW_SHOWNOACTIVATE);
        Ok(window)
    }
}

/// Keeps the overlay directly above the desktop, below every app. Win+D reorders windows, so this is
/// repeated. Being owned by the desktop keeps the window visible while the desktop is raised.
pub fn place_overlay(window: HWND) {
    let (width, height) = screen_size();
    unsafe {
        let above = GetWindow(GetShellWindow(), GW_HWNDPREV).ok();
        let mut area = RECT::default();
        let _ = GetWindowRect(window, &mut area);
        let placed = above == Some(window);
        if placed && area == (RECT { left: 0, top: 0, right: width, bottom: height }) {
            return;
        }
        let order = if placed { SWP_NOZORDER } else { SET_WINDOW_POS_FLAGS(0) };
        let _ = SetWindowPos(window, above, 0, 0, width, height, SWP_NOACTIVATE | SWP_NOSENDCHANGING | order);
    }
}
