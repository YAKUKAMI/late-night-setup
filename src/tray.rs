//! The tray icon, its menu and the shortcuts. They run on a thread of their own, because an open
//! menu blocks its thread.
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::OnceLock;
use windows::core::{w, Result, HSTRING};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT};
use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Player,
    Light,
    Lyrics,
    Background,
    Earlier,
    Later,
    Quit,
}

/// What is switched on, for the check marks in the menu.
pub static LIGHT: AtomicBool = AtomicBool::new(true);
pub static LYRICS: AtomicBool = AtomicBool::new(true);
pub static BACKGROUND: AtomicBool = AtomicBool::new(true);

struct Item {
    action: Action,
    label: &'static str,
    /// The key pressed with Ctrl+Alt: its virtual key code and its name.
    key: Option<(u32, &'static str)>,
    checked: Option<&'static AtomicBool>,
    line_above: bool,
}

const fn item(action: Action, label: &'static str, key: Option<(u32, &'static str)>) -> Item {
    Item { action, label, key, checked: None, line_above: false }
}

static MENU: [Item; 7] = [
    item(Action::Player, "Full-screen player", Some((0x50, "P"))),
    Item { checked: Some(&LIGHT), ..item(Action::Light, "Edge light", Some((0x45, "E"))) },
    Item { checked: Some(&LYRICS), ..item(Action::Lyrics, "Lyrics", Some((0x4C, "L"))) },
    Item { checked: Some(&BACKGROUND), ..item(Action::Background, "Background", Some((0x42, "B"))) },
    Item { line_above: true, ..item(Action::Earlier, "Words 0.1 s earlier", Some((0xDB, "["))) },
    item(Action::Later, "Words 0.1 s later", Some((0xDD, "]"))),
    Item { line_above: true, ..item(Action::Quit, "Quit", None) },
];

const TRAY_MESSAGE: u32 = WM_APP;
static ACTIONS: OnceLock<Sender<Action>> = OnceLock::new();
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

pub fn start(actions: Sender<Action>) {
    let _ = ACTIONS.set(actions);
    std::thread::spawn(|| {
        if let Err(error) = run() {
            eprintln!("tray: {error}");
        }
    });
}

fn run() -> Result<()> {
    unsafe {
        let module = GetModuleHandleW(None)?;
        let class = WNDCLASSW { lpfnWndProc: Some(handle), hInstance: module.into(), lpszClassName: w!("LateNightTray"), ..Default::default() };
        RegisterClassW(&class);
        // Explorer announces a new taskbar to top-level windows only, so this is a hidden one.
        let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        let window =
            CreateWindowExW(WS_EX_TOOLWINDOW, class.lpszClassName, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(module.into()), None)?;
        add_icon(window)?;
        for (id, item) in MENU.iter().enumerate() {
            if let Some((key, name)) = item.key {
                if RegisterHotKey(Some(window), id as i32, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, key).is_err() {
                    eprintln!("shortcut Ctrl+Alt+{name} is taken by another app");
                }
            }
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
        Ok(())
    }
}

/// Removes the icon; Windows would keep it until the mouse passes over it.
pub fn stop() {
    unsafe {
        if let Ok(window) = FindWindowW(w!("LateNightTray"), None) {
            SendMessageW(window, WM_CLOSE, None, None);
        }
    }
}

unsafe extern "system" fn handle(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match message {
            TRAY_MESSAGE if [WM_RBUTTONUP, WM_LBUTTONUP].contains(&(lparam.0 as u32)) => show_menu(window),
            WM_HOTKEY => send(wparam.0),
            WM_CLOSE => {
                let _ = Shell_NotifyIconW(NIM_DELETE, &icon_data(window));
            }
            _ if Some(&message) == TASKBAR_CREATED.get() => drop(add_icon(window)),
            _ => return DefWindowProcW(window, message, wparam, lparam),
        }
        LRESULT(0)
    }
}

fn send(item: usize) {
    if let (Some(item), Some(actions)) = (MENU.get(item), ACTIONS.get()) {
        let _ = actions.send(item.action);
    }
}

unsafe fn show_menu(window: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        for (id, item) in MENU.iter().enumerate() {
            if item.line_above {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            }
            let keys = item.key.map_or(String::new(), |(_, name)| format!("\tCtrl+Alt+{name}"));
            let checked = item.checked.is_some_and(|checked| checked.load(Ordering::Relaxed));
            // Zero means that nothing was picked.
            let _ = AppendMenuW(menu, if checked { MF_CHECKED } else { MF_STRING }, id + 1, &HSTRING::from(format!("{}{keys}", item.label)));
        }
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Without this the menu stays open when the user clicks elsewhere.
        let _ = SetForegroundWindow(window);
        let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, None, window, None);
        let _ = DestroyMenu(menu);
        if picked.0 > 0 {
            send(picked.0 as usize - 1);
        }
    }
}

fn icon_data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: window, uID: 1, ..Default::default() }
}

/// A pink square ring, like the light around the screen.
fn add_icon(window: HWND) -> Result<()> {
    const SIZE: usize = 32;
    let pixels: Vec<u8> = (0..SIZE * SIZE)
        .flat_map(|i| {
            let (x, y) = (i % SIZE, i / SIZE);
            let edge = x.min(y).min(SIZE - 1 - x).min(SIZE - 1 - y);
            if (3..8).contains(&edge) { [255, 90, 200, 255] } else { [0; 4] }
        })
        .collect();
    let mask = [0u8; SIZE * SIZE / 8];
    let mut data = icon_data(window);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = TRAY_MESSAGE;
    for (to, from) in data.szTip.iter_mut().zip("Late Night Setup".encode_utf16()) {
        *to = from;
    }
    unsafe {
        data.hIcon = CreateIcon(None, SIZE as i32, SIZE as i32, 1, 32, mask.as_ptr(), pixels.as_ptr())?;
        Shell_NotifyIconW(NIM_ADD, &data).ok()?;
        DestroyIcon(data.hIcon)
    }
}
