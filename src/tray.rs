#[cfg(target_os = "windows")]
use crate::actions::Action;
use crate::models::Store;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuId, MenuItem},
    Icon, TrayIcon, TrayIconBuilder, TrayIconEvent,
};
#[cfg(target_os = "windows")]
use tray_icon::{MouseButton, MouseButtonState};
#[cfg(target_os = "windows")]
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone)]
pub enum Event {
    Show,
    Quit,
    #[cfg(target_os = "windows")]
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
        let builder = TrayIconBuilder::new().with_icon(image);
        #[cfg(target_os = "macos")]
        let builder = builder.with_icon_as_template(true);
        let icon = builder
            .with_menu_on_left_click(cfg!(target_os = "macos"))
            .with_tooltip("Codex Switcher")
            .build()
            .ok()?;
        Some(Self {
            icon,
            events: vec![],
        })
    }
    #[cfg(target_os = "macos")]
    pub fn update(&mut self, s: &Store) {
        use tray_icon::menu::PredefinedMenuItem;
        let menu = Menu::new();
        let open = MenuItem::new("打开 Codex Switcher", true, None);
        let quit = MenuItem::new("退出", true, None);
        let _ = menu.append(&open);
        let _ = menu.append(&PredefinedMenuItem::separator());
        for label in quota_labels(s) {
            let _ = menu.append(&MenuItem::new(label, false, None));
        }
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&quit);
        self.events = vec![
            (open.id().clone(), Event::Show),
            (quit.id().clone(), Event::Quit),
        ];
        self.icon.set_menu(Some(Box::new(menu)));
    }

    #[cfg(target_os = "windows")]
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
        #[cfg(target_os = "macos")]
        while TrayIconEvent::receiver().try_recv().is_ok() {}
        #[cfg(target_os = "windows")]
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
fn quota_labels(s: &Store) -> Vec<String> {
    let Some(id) = s.active.as_ref() else {
        return vec!["暂无当前账号".into()];
    };
    let Some(usage) = s
        .usage
        .get(id)
        .filter(|u| u.error.is_empty() && !u.windows.is_empty())
    else {
        return vec!["当前额度暂不可用".into()];
    };
    let labels: Vec<_> = usage
        .windows
        .iter()
        .filter(|(name, _, _)| !name.contains(" · "))
        .map(|(name, remaining, _)| {
            let label = match name.as_str() {
                "5h 额度" => "5 小时额度",
                "周额度" => "本周额度",
                other => other,
            };
            format!("{label}    {remaining:.0}%")
        })
        .collect();
    if labels.is_empty() {
        return vec!["当前额度暂不可用".into()];
    }
    labels
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn menu_follows_active_account_and_hides_stale_quota() {
    use crate::models::Usage;
    let mut store = Store::default();
    for (id, remaining) in [("one", 85.), ("two", 26.)] {
        store.usage.insert(
            id.into(),
            Usage {
                windows: vec![
                    ("5h 额度".into(), remaining, None),
                    ("周额度".into(), 96., None),
                    ("extra · 周额度".into(), 55., None),
                ],
                ..Usage::default()
            },
        );
    }
    assert_eq!(quota_labels(&store), ["暂无当前账号"]);
    store.active = Some("one".into());
    assert_eq!(
        quota_labels(&store),
        ["5 小时额度    85%", "本周额度    96%"]
    );
    store.active = Some("two".into());
    assert_eq!(quota_labels(&store)[0], "5 小时额度    26%");
    store.usage.get_mut("two").unwrap().error = "failed".into();
    assert_eq!(quota_labels(&store), ["当前额度暂不可用"]);
}

#[cfg(target_os = "macos")]
fn native_window(window: &gpui::Window) -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
        return None;
    };
    // GPUI owns the view for the lifetime of the borrowed window on the main thread.
    let view = unsafe { raw.ns_view.cast::<objc2_app_kit::NSView>().as_ref() };
    view.window()
}

#[cfg(target_os = "macos")]
pub fn visible(window: &mut gpui::Window, show: bool) {
    if show {
        window.activate_window();
    } else if let Some(native) = native_window(window) {
        native.orderOut(None);
    }
}

#[cfg(target_os = "macos")]
pub fn frame(window: &gpui::Window) {
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSWindowButton};
    let main = objc2::MainThreadMarker::new().expect("AppKit main thread");
    // GPUI sets Regular during launch, overriding LSUIElement.
    NSApplication::sharedApplication(main)
        .setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    if let Some(native) = native_window(window) {
        if let Some(button) = native.standardWindowButton(NSWindowButton::MiniaturizeButton) {
            // NSWindow owns the button and implements the one-argument orderOut: action.
            unsafe {
                button.setTarget(Some(&native));
                button.setAction(Some(objc2::sel!(orderOut:)));
            }
        }
    }
}
