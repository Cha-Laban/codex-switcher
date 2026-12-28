#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]
mod actions;
mod codex;
mod dialogs;
mod models;
mod nas;
mod process;
mod profile;
mod progress;
mod store;
#[cfg(test)]
mod tests;
mod transfer;
mod tray;
mod ui;
mod updater;

use fs2::FileExt;
use gpui::*;
use std::{fs, time::Duration};
use tray::{Event, Tray};

fn clock(time: i64) -> String {
    chrono::DateTime::from_timestamp(time, 0)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}
fn main() {
    if updater::maybe_apply() { return; }
    if fs::create_dir_all(store::root()).is_err() {
        return;
    }
    let Ok(lock) = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(store::root().join("app.lock"))
    else {
        return;
    };
    let exit = std::env::args().any(|a| a == "--exit-for-update");
    let signal = store::root().join("window.request");
    if lock.try_lock_exclusive().is_err() {
        let _ = fs::write(&signal, if exit { "quit" } else { "show" });
        if exit {
            for _ in 0..100 {
                std::thread::sleep(Duration::from_millis(120));
                if lock.try_lock_exclusive().is_ok() {
                    return;
                }
            }
            let _ = fs::remove_file(&signal);
            std::process::exit(1);
        }
        return;
    }
    if exit {
        return;
    }
    let _ = fs::remove_file(&signal);
    updater::cleanup();
    if let Ok(entries) = fs::read_dir(store::root()) {
        for e in entries.flatten() {
            let name = e.file_name();
            let temporary = name
                .to_str()
                .and_then(|n| n.strip_prefix("session-"))
                .is_some_and(|suffix| {
                    suffix.len() == 6 && suffix.bytes().all(|c| c.is_ascii_alphanumeric())
                });
            if temporary && e.file_type().is_ok_and(|t| t.is_dir()) {
                let _ = fs::remove_dir_all(e.path());
            }
        }
    }
    let state = match store::load() {
        Ok(s) => s,
        Err(e) => {
            rfd::MessageDialog::new().set_description(e).show();
            return;
        }
    };
    let application = Application::new();
    #[cfg(target_os = "macos")]
    application.on_reopen(|cx| {
        if let Some(window) = cx.windows().first().copied() {
            let _ = window.update(cx, |_, window, cx| {
                window.activate_window();
                cx.activate(true);
            });
        }
    });
    application
        .with_assets(SwitcherAssets)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            gpui_component::set_locale("zh-CN");
            ui::theme(state.settings.dark, cx);
            let mut tray = Tray::new();
            if let Some(t) = &mut tray {
                t.update(&state);
            }
            let bounds = Bounds::centered(None, size(px(800.), px(500.)), cx);
            let options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Codex Switcher".into()),
                    ..gpui_component::TitleBar::title_bar_options()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(600.), px(300.))),
                ..Default::default()
            };
            let mut content = None;
            let handle = cx
                .open_window(options, |window, cx| {
                    let hide = tray.is_some();
                    if hide || cfg!(target_os = "windows") {
                        tray::frame(window);
                    }
                    window.on_window_should_close(cx, move |window, cx| {
                        if hide {
                            tray::visible(window, false);
                        } else {
                            cx.quit();
                        }
                        false
                    });
                    let view = cx.new(|cx| ui::Main::new(state, tray, window, cx));
                    content = Some(view.clone());
                    cx.new(|cx| gpui_component::Root::new(view, window, cx))
                })
                .expect("无法打开窗口");
            let content = content.unwrap();
            cx.activate(true);
            cx.spawn(async move |cx| loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                if handle
                    .update(cx, |_, window, cx| {
                        content.update(cx, |view, cx| {
                            if let Ok(request) = fs::read_to_string(&signal) {
                                if request == "show" {
                                    let _ = fs::remove_file(&signal);
                                    tray::visible(window, true);
                                    cx.activate(true);
                                } else if request == "quit" && !view.working() {
                                    let _ = fs::remove_file(&signal);
                                    cx.quit();
                                    return;
                                }
                            }
                            if let Some(tray) = &view.tray {
                                for event in tray.poll() {
                                    match event {
                                        Event::Show => {
                                            tray::visible(window, true);
                                            cx.activate(true);
                                        }
                                        #[cfg(target_os = "windows")]
                                        Event::Run(action) => {
                                            if matches!(action, actions::Action::Switch(_)) {
                                                tray::visible(window, true);
                                                window.activate_window();
                                            }
                                            view.run(action, cx)
                                        }
                                        #[cfg(target_os = "macos")]
                                        Event::Quit => view.request_quit(cx),
                                        #[cfg(target_os = "windows")]
                                        Event::Quit if !view.working() => cx.quit(),
                                        #[cfg(target_os = "windows")]
                                        Event::Quit => {
                                            view.message = "正在处理请求，请完成后退出".into();
                                            cx.notify();
                                        }
                                    }
                                }
                            }
                            view.tick(cx);
                        })
                    })
                    .is_err()
                {
                    break;
                }
            })
            .detach();
        });
}

struct SwitcherAssets;
impl gpui::AssetSource for SwitcherAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        let svg:&'static [u8]=match path {
            "switcher/terminal.svg" => include_bytes!("../assets/terminal.svg"),
            "switcher/refresh.svg"=>br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="black" stroke-width="1.9" stroke-linejoin="round" stroke-linecap="round"><path d="M20.5 9a8.75 8.75 0 1 0 .1 5.8M20.5 3.5V9H15"/></svg>"#,
            "switcher/switch.svg"=>br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="black" stroke-width="2" stroke-linejoin="round"><path d="M4 8h16l-4-4M20 16H4l4 4"/></svg>"#,
            _=>return gpui_component_assets::Assets.load(path),
        };
        Ok(Some(std::borrow::Cow::Borrowed(svg)))
    }
    fn list(&self, path: &str) -> gpui::Result<Vec<gpui::SharedString>> {
        let mut items = gpui_component_assets::Assets.list(path)?;
        items.extend(
            [
                "switcher/refresh.svg",
                "switcher/switch.svg",
                "switcher/terminal.svg",
            ]
            .into_iter()
            .filter(|p| p.starts_with(path))
            .map(gpui::SharedString::from),
        );
        Ok(items)
    }
}
