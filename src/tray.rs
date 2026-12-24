use crate::{actions::Action, models::Store};
#[cfg(target_os = "windows")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuId, MenuItem},
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};
#[cfg(target_os = "windows")]
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone)]
pub enum Event {
    Show,
    Quit,
    Run(Action),
}
pub struct Tray {
    icon: TrayIcon,
    events: Vec<(MenuId, Event)>,
}
impl Tray {
    pub fn new() -> Option<Self> {
        #[cfg(target_os = "windows")]
        let image = Icon::from_resource(1, Some((32, 32))).ok()?;
        #[cfg(target_os = "macos")]
        let image = {
            let decoded = image::load_from_memory(include_bytes!("../assets/tray.png"))
                .ok()?
                .to_rgba8();
            let (w, h) = decoded.dimensions();
            Icon::from_rgba(decoded.into_raw(), w, h).ok()?
        };
        let icon = TrayIconBuilder::new()
            .with_icon(image)
            .with_menu_on_left_click(false)
            .with_tooltip("Codex Switcher")
            .build()
            .ok()?;
        Some(Self {
            icon,
            events: vec![],
        })
    }
    pub fn update(&mut self, s: &Store) {
        let menu = Menu::new();
        self.events.clear();
        let mut add = |name: &str, ev: Event| {
            let item = MenuItem::new(name, true, None);
            if menu.append(&item).is_ok() {
                self.events.push((item.id().clone(), ev));
            }
        };
        add("打开 Codex Switcher", Event::Show);
        add("刷新额度", Event::Run(Action::Refresh(None)));
        if !s.settings.endpoint.is_empty() {
            add("同步 WebDAV", Event::Run(Action::Sync));
        }
        let mut tip = String::from("Codex Switcher");
        for a in s.ordered(false) {
            let id = &a.id;
            let usage = s
                .usage
                .get(id)
                .map(|u| {
                    u.windows
                        .iter()
                        .map(|(name, n, _)| format!("{name} {n:.0}%"))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default();
            if s.active.as_ref() == Some(id) {
                tip = format!("{}  {}", a.email, usage);
            } else {
                add(
                    &format!("切换到 {}  {}", a.label(), usage),
                    Event::Run(Action::Switch(id.clone())),
                );
            }
        }
        add("退出", Event::Quit);
        let _ = self
            .icon
            .set_tooltip(Some(tip.chars().take(120).collect::<String>()));
        self.icon.set_menu(Some(Box::new(menu)));
    }
    pub fn poll(&self) -> Vec<Event> {
        let mut queue = vec![];
        while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
            if matches!(
                ev,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                queue.push(Event::Show);
            }
        }
        while let Ok(ev) = MenuEvent::receiver().try_recv() {
            if let Some((_, action)) = self.events.iter().find(|(id, _)| id == &ev.id) {
                queue.push(action.clone())
            }
        }
        queue
    }
}
#[cfg(target_os = "windows")]
pub fn visible(window: &mut gpui::Window, show: bool) {
    if let Ok(handle) = HasWindowHandle::window_handle(window) {
        if let RawWindowHandle::Win32(h) = handle.as_raw() {
            unsafe {
                let hwnd = h.hwnd.get() as *mut std::ffi::c_void;
                ShowWindow(hwnd, if show { SW_RESTORE } else { SW_HIDE });
                if show {
                    SetForegroundWindow(hwnd);
                }
            }
        }
    }
}
#[cfg(target_os = "windows")]
pub fn frame(window: &gpui::Window) {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(h) = handle.as_raw() else {
        return;
    };
    let hwnd = h.hwnd.get() as *mut std::ffi::c_void;
    unsafe {
        for (kind, size) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
            let n = GetSystemMetrics(size);
            let icon = LoadImageW(
                GetModuleHandleW(std::ptr::null()),
                1usize as *const u16,
                IMAGE_ICON,
                n,
                n,
                LR_SHARED,
            );
            if !icon.is_null() {
                SendMessageW(hwnd, WM_SETICON, kind as usize, icon as isize);
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub fn visible(window: &mut gpui::Window, show: bool) {
    if show {
        window.activate_window();
    } else {
        window.minimize_window();
    }
}
#[cfg(target_os = "macos")]
pub fn frame(_: &gpui::Window) {}
