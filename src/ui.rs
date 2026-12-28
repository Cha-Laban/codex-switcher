use crate::{
    actions::{self, Action},
    clock,
    models::{now, Account, Movement, Settings, Store, Usage},
    transfer::{Batch, Export, Format},
    tray::Tray,
};
use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    button::{Button, ButtonCustomVariant, ButtonVariants},
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu, PopupMenuItem},
    switch::Switch,
    Disableable, Icon, IconName as I, Sizable, Theme, ThemeMode,
};
use std::{collections::BTreeSet, path::PathBuf, time::Instant};
pub(crate) mod details;
mod panels;
mod update_ui;
use details::*;

type Field = Entity<InputState>;
type Ctx<'a> = Context<'a, Main>;
#[derive(Clone, Copy, PartialEq)]
enum Panel {
    Home,
    Trash,
    Settings,
    Import,
    Choose,
    Export,
    Note,
    Detail,
    Progress,
}
impl Panel {
    fn list(self) -> bool {
        matches!(self, Self::Home | Self::Trash)
    }
    fn inline(self) -> bool {
        matches!(
            self,
            Self::Import | Self::Choose | Self::Export | Self::Settings | Self::Detail
        )
    }
}
#[derive(Clone, Copy, PartialEq)]
enum ImportTab {
    Browser,
    Json,
    Files,
    Capture,
}
pub struct Main {
    origin: Panel,
    state: Store,
    pub tray: Option<Tray>,
    pub busy: bool,
    pub message: String,
    selected: BTreeSet<String>,
    background: bool,
    quitting: bool,
    update: crate::updater::Manager,
    update_auto: bool,
    update_revision: u64,
    refreshing: Option<String>,
    cycle: Option<actions::RefreshBatch>,
    pending: std::collections::VecDeque<Action>,
    notice_until: i64,
    login: Option<crate::progress::Login>,
    login_display: Option<(crate::progress::LoginPhase, u64)>,

    scan: Instant,
    pull: Instant,
    refresh: Instant,
    panel: Panel,
    fields: Vec<Field>,
    feedback: String,
    verified: bool,
    testing: bool,
    show_pass: bool,
    draft: Settings,
    tab: ImportTab,
    compact: bool,
    overwrite: bool,
    files: Vec<PathBuf>,
    batch: Batch,
    export: Option<Export>,
    note_id: String,
    progress: Option<crate::progress::Progress>,
    last_step: usize,
    failed: bool,
    queued: Option<Action>,
    minute: i64,
}
pub fn theme(dark: bool, cx: &mut App) {
    Theme::change(
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        None,
        cx,
    );
    let t = Theme::global_mut(cx);
    t.colors.primary = rgb(0x2856ea).into();
    t.colors.primary_hover = rgb(0x396aff).into();
    t.colors.primary_active = rgb(0x1942cd).into();
    t.colors.primary_foreground = rgb(0xffffff).into();
}
#[derive(Clone, Copy)]
struct Colors {
    dark: bool,
    base: u32,
    card: u32,
    ink: u32,
    sub: u32,
    line: u32,
    button: u32,
    accent: u32,
    blue: u32,
    selected: u32,
    mint: u32,
}
impl Colors {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                dark,
                base: 0x161b24,
                card: 0x1e2530,
                ink: 0xf3f3f3,
                sub: 0xa3b2c6,
                line: 0x343e4d,
                button: 0x303c4d,
                accent: 0x55d6ac,
                blue: 0x99baff,
                selected: 0x223451,
                mint: 0x173c3a,
            }
        } else {
            Self {
                dark,
                base: 0xfafafb,
                card: 0xffffff,
                ink: 0x1c293d,
                sub: 0x63748b,
                line: 0xdfe6ee,
                button: 0xe7edf5,
                accent: 0x087e61,
                blue: 0x214fe3,
                selected: 0xe7eeff,
                mint: 0xe0f7f0,
            }
        }
    }
}
fn row() -> Div {
    div().flex().items_center().gap_2()
}
fn column() -> Div {
    div().flex().flex_col().gap_2()
}
fn muted(label: impl Into<String>, c: Colors) -> Div {
    let text: String = label.into();
    div().text_xs().text_color(rgb(c.sub)).child(text)
}
trait ButtonState {
    fn unavailable(self, disabled: bool) -> Self;
}
impl ButtonState for Button {
    fn unavailable(self, disabled: bool) -> Self {
        if disabled {
            self.disabled(true).cursor_not_allowed()
        } else {
            self.cursor_pointer()
        }
    }
}
fn btn(
    id: impl Into<String>,
    label: impl Into<String>,
    cx: &mut Ctx,
    f: impl Fn(&mut Main, &mut Window, &mut Ctx) + 'static,
) -> Button {
    let id: String = id.into();
    let label: String = label.into();
    let mut b = Button::new(SharedString::from(id)).small().cursor_pointer();
    if !label.is_empty() {
        b = b.label(label);
    }
    b.on_click(cx.listener(move |v, _, w, cx| {
        f(v, w, cx);
        cx.notify();
    }))
}
enum Tone {
    Neutral,
    Soft,
    Primary,
    Warning,
    Danger,
}

fn action_button(
    id: &'static str,
    label: &str,
    icon: Option<Icon>,
    tone: Tone,
    c: Colors,
    cx: &mut Ctx,
    click: impl Fn(&mut Main, &mut Window, &mut Ctx) + 'static,
) -> Button {
    let (bg, fg, hover, pressed) = match tone {
        Tone::Neutral if c.dark => (c.button, c.ink, 0x3d4b60, 0x475873),
        Tone::Neutral => (0xf2f4f7, 0x364153, 0xe8ecf1, 0xdde3eb),
        Tone::Soft if c.dark => (c.selected, c.blue, 0x2c4570, 0x34517f),
        Tone::Soft => (0xebf2ff, c.blue, 0xdce9ff, 0xcddfff),
        Tone::Primary => (0x2856ea, 0xffffff, 0x204ad4, 0x163db8),
        Tone::Warning if c.dark => (0x493224, 0xffc082, 0x593b25, 0x68472e),
        Tone::Warning => (0xfff3e4, 0xab510e, 0xffe8cc, 0xffdbaf),
        Tone::Danger if c.dark => (0x4e282f, 0xffa7ac, 0x622e39, 0x733845),
        Tone::Danger => (0xffeded, 0xbf3039, 0xffdee1, 0xffcdd1),
    };
    let style = ButtonCustomVariant::new(cx)
        .color(rgb(bg).into())
        .foreground(rgb(fg).into())
        .hover(rgb(hover).into())
        .active(rgb(pressed).into());
    btn(id, "", cx, click)
        .custom(style)
        .h(px(30.))
        .px(px(11.))
        .rounded_lg()
        .child(
            row()
                .gap_1()
                .text_size(px(13.))
                .when_some(icon, |s, i| s.child(i.with_size(px(14.))))
                .child(label.to_string()),
        )
}
fn action_bar(c: Colors) -> Div {
    row()
        .flex_none()
        .border_t_1()
        .border_color(rgb(c.line))
        .pt(px(10.))
        .px_1()
        .justify_end()
}

fn job(id: String, label: &str, cx: &mut Ctx, a: Action) -> Button {
    btn(id, label, cx, move |v, _, cx| v.run(a.clone(), cx))
}
type Callback = Box<dyn Fn(&mut Main, &mut Window, &mut Ctx)>;
fn menu(trigger: Button, items: Vec<(String, Callback, bool)>, cx: &mut Ctx) -> impl IntoElement {
    let entity = cx.weak_entity();
    let items: Vec<_> = items
        .into_iter()
        .map(|(s, f, disabled)| (s, std::rc::Rc::new(f), disabled))
        .collect();
    trigger.dropdown_menu_with_anchor(Corner::TopRight, move |mut menu, _, _| {
        if items.len() > 6 {
            menu = menu.scrollable(true).max_h(px(252.));
        }
        for (name, f, disabled) in &items {
            if name.is_empty() {
                menu = menu.separator();
                continue;
            }
            let handle = entity.clone();
            let f = f.clone();
            let label = name.clone();
            let off = *disabled;
            menu = menu.item(
                PopupMenuItem::element(move |_, _| {
                    let text = div().w_full().text_sm().child(label.clone());
                    if off {
                        text.cursor_not_allowed()
                    } else {
                        text.cursor_pointer()
                    }
                })
                .disabled(*disabled)
                .on_click(move |_, w, cx| {
                    let _ = handle.update(cx, |v, cx| {
                        f(v, w, cx);
                        cx.notify();
                    });
                }),
            );
        }
        menu
    })
}
fn choice(
    label: impl Into<String>,
    f: impl Fn(&mut Main, &mut Window, &mut Ctx) + 'static,
) -> (String, Callback, bool) {
    (label.into(), Box::new(f), false)
}
fn field(
    value: &str,
    placeholder: &str,
    secret: bool,
    multi: bool,
    w: &mut Window,
    cx: &mut Ctx,
) -> Field {
    cx.new(|cx| {
        InputState::new(w, cx)
            .multi_line(multi)
            .masked(secret)
            .placeholder(placeholder.to_string())
            .default_value(value.to_string())
    })
}
fn color(n: f64) -> u32 {
    if n < 10. {
        0xe5484d
    } else if n < 30. {
        0xf28a19
    } else {
        0x13b866
    }
}
fn plan(a: &Account, u: Option<&Usage>) -> String {
    u.filter(|v| !v.plan.is_empty())
        .map(|v| v.plan.clone())
        .or_else(|| a.plan_type.clone())
        .unwrap_or("--".into())
}
impl Main {
    pub fn new(state: Store, tray: Option<Tray>, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            state,
            tray,
            busy: false,
            message: String::new(),
            selected: BTreeSet::new(),
            background: false,
            quitting: false,
            update: crate::updater::Manager::new(),
            update_auto: crate::updater::auto_check(),
            update_revision: 0,
            refreshing: None,
            cycle: None,
            pending: Default::default(),
            notice_until: 0,
            login: None,
            login_display: None,

            scan: Instant::now(),
            pull: Instant::now(),
            refresh: Instant::now(),
            progress: None,
            last_step: 0,
            failed: false,
            queued: None,
            minute: now() / 60,
            origin: Panel::Home,
            panel: Panel::Home,
            fields: vec![],
            feedback: String::new(),
            verified: false,
            testing: false,
            show_pass: false,
            draft: Settings::default(),
            tab: ImportTab::Browser,
            compact: false,
            overwrite: true,
            files: vec![],
            batch: Batch::default(),
            export: None,
            note_id: String::new(),
        };
        if view.update_auto && matches!(view.update.snapshot(), crate::updater::State::Idle) {
            view.update.check();
        }
        if view.state.settings.endpoint.is_empty() && std::env::args().any(|arg| arg == "--connect")
        {
            view.open(Panel::Settings, w, cx);
        } else {
            view.run(Action::Init, cx);
        }
        view
    }
    #[cfg(target_os = "macos")]
    pub fn request_quit(&mut self, cx: &mut Context<Self>) {
        self.quitting = true;
        if let Some(login) = &self.login {
            login.set(crate::progress::LoginPhase::Cancelled);
        }
        if let Some(progress) = &self.progress {
            progress.cancel();
        }
        cx.notify();
    }

    pub fn tick(&mut self, cx: &mut Context<Self>) {
        self.update_tick(cx);
        if self.quitting {
            if !self.working() {
                cx.quit();
            }
            return;
        }
        if let Some(a) = &self.login {
            let next = Some((a.phase(), a.remaining()));
            if self.login_display != next {
                self.login_display = next;
                cx.notify();
            }
        }
        if self.notice_until > 0 && now() >= self.notice_until {
            self.notice_until = 0;
            cx.notify();
        }
        if self.minute != now() / 60 {
            self.minute = now() / 60;
            cx.notify();
        }
        if let Some(p) = &self.progress {
            if p.current() != self.last_step {
                self.last_step = p.current();
                cx.notify();
            }
        }
        if !self.panel.list() || self.working() || self.scan.elapsed().as_secs() < 60 {
            return;
        }
        let cfg = &self.state.settings;
        let sync = cfg.auto && self.pull.elapsed().as_secs() >= cfg.sync_minutes * 60;
        let refresh =
            cfg.refresh_minutes > 0 && self.refresh.elapsed().as_secs() >= cfg.refresh_minutes * 60;
        self.scan = Instant::now();
        if sync {
            self.pull = Instant::now();
        }
        if refresh {
            self.refresh = Instant::now();
        }
        self.run(Action::Tick(sync, refresh), cx);
    }
    pub fn working(&self) -> bool {
        self.busy || self.background || self.testing
    }
    fn refreshing_id(&self, id: &str) -> bool {
        self.refreshing.as_deref() == Some(id)
            || self
                .pending
                .iter()
                .any(|a| matches!(a,Action::Refresh(Some(k)) if k==id))
    }
    fn advance(&mut self, cx: &mut Ctx) {
        if self.quitting {
            return;
        }
        // Keep one writer. Foreground operations take precedence over queued quota reads.
        if let Some(index) = self
            .pending
            .iter()
            .position(|job| !matches!(job, Action::Refresh(_) | Action::Subscription(_) | Action::Quota(_) | Action::Tick(..) | Action::Sync))
        {
            if let Some(action) = self.pending.remove(index) {
                self.start(action, cx);
            }
        } else if let Some(next) = self.queued.take() {
            self.start(next, cx);
        } else if let Some(action) = self.pending.pop_front() {
            self.start(action, cx);
        } else if let Some(batch) = &mut self.cycle {
            if let Some(id) = batch.next(&self.state) {
                self.start(Action::Quota(id), cx);
            } else {
                if batch.manual && self.notice_until <= now() && self.panel != Panel::Progress {
                    self.message = batch.summary();
                    self.notice_until = now() + 5;
                }
                self.cycle = None;
            }
        }
        cx.notify();
    }
    pub fn run(&mut self, action: Action, cx: &mut Context<Self>) {
        let switching = matches!(action, Action::Switch(_) | Action::Restore);
        if self.busy || (self.background && switching) {
            if switching && self.panel.list() && self.progress.is_none() && self.login.is_none() {
                self.queued = Some(action);
                self.panel = Panel::Progress;
                self.message = "正在等待当前操作结束".into();
                cx.notify();
            }
            return;
        }
        let importing_login = self.panel == Panel::Import
            && self.tab == ImportTab::Browser
            && matches!(action, Action::Login);
        if !self.panel.list()
            && !importing_login
            && !(matches!(action, Action::Sync | Action::Refresh(None))
                && self.panel.inline()
                && !self.testing)
            && !(self.panel == Panel::Detail
                && matches!(action, Action::Refresh(_) | Action::Subscription(_)))
        {
            return;
        }
        if let Action::Refresh(Some(id)) = &action {
            if self.refreshing_id(id) {
                return;
            }
            if self.cycle.as_mut().is_some_and(|b| b.prioritize(id)) {
                self.message = "已优先安排该账号刷新".into();
                if self.panel == Panel::Detail {
                    self.feedback = self.message.clone();
                }
                self.notice_until = now() + 3;
                cx.notify();
                return;
            }
        }
        if matches!(action, Action::Refresh(None))
            && (self.cycle.is_some()
                || self
                    .pending
                    .iter()
                    .any(|a| matches!(a, Action::Refresh(None))))
        {
            return;
        }
        if self.background {
            if matches!(action, Action::Login) {
                self.busy = true;
                self.login = Some(crate::progress::Login::new());
            }
            if matches!(action, Action::Sync)
                && self.pending.iter().any(|a| matches!(a, Action::Sync))
            {
                return;
            }
            if let Action::Subscription(id) = &action {
                if self
                    .pending
                    .iter()
                    .any(|job| matches!(job,Action::Subscription(k) if k==id))
                {
                    return;
                }
                self.feedback = "已安排刷新订阅".into();
            }
            self.pending.push_back(action);
            self.message = "已排队，当前请求结束后处理".into();
            self.notice_until = now() + 4;
            cx.notify();
            return;
        }
        self.start(action, cx);
    }
    fn start(&mut self, action: Action, cx: &mut Ctx) {
        let switching = matches!(action, Action::Switch(_) | Action::Restore);
        let importing_login = self.panel == Panel::Import
            && self.tab == ImportTab::Browser
            && matches!(action, Action::Login);
        let mut progress = crate::progress::Progress::default();
        if matches!(action, Action::Login) {
            self.feedback.clear();
            if self
                .login
                .as_ref()
                .is_some_and(|a| a.phase() == crate::progress::LoginPhase::Cancelled)
            {
                self.busy = false;
                self.login = None;
                self.feedback = "已取消授权，未添加账号".into();
                self.message = self.feedback.clone();
                self.notice_until = now() + 4;
                self.advance(cx);
                return;
            }
            self.login.get_or_insert_with(crate::progress::Login::new);
            progress.login = self.login.clone();
        }
        if switching {
            self.note_id = if let Action::Switch(id) = &action {
                id.clone()
            } else {
                String::new()
            };
            self.progress = Some(progress.clone());
            self.last_step = 0;
            self.failed = false;
            self.panel = Panel::Progress;
        }
        let manual = matches!(action, Action::Refresh(None));
        let prepare = manual
            || (matches!(action, Action::Init | Action::Tick(_, true))
                && self.state.settings.refresh_minutes > 0);
        if prepare {
            self.cycle = Some(Default::default());
            self.refresh = Instant::now();
        }
        let row = matches!(action, Action::Quota(_));
        let background = matches!(
            action,
            Action::Init
                | Action::Tick(..)
                | Action::Refresh(_)
                | Action::Quota(_)
                | Action::Subscription(_)
        );
        self.refreshing = match &action {
            Action::Refresh(Some(id)) | Action::Quota(id) => Some(id.clone()),
            _ => None,
        };
        let target = match &action {
            Action::Refresh(Some(id)) | Action::Quota(id) | Action::Subscription(id) => {
                Some(id.clone())
            }
            _ => None,
        };
        self.background = background;
        self.busy = !background;
        let old_dark = self.state.settings.dark;
        let feedback = !matches!(action, Action::Sync);
        if manual {
            self.notice_until = 0;
        }
        if !background {
            self.message = match action {
                Action::Login => "正在启动浏览器授权…",
                Action::Switch(_) | Action::Restore => "正在切换，请勿操作桌面端",
                Action::Sync => "正在同步 NAS…",
                _ => "正在处理…",
            }
            .into();
        }
        if self.panel == Panel::Detail && target.as_ref() == Some(&self.note_id) {
            self.feedback = "正在刷新…".into();
        }
        let progress_login = matches!(action, Action::Login);
        let mut state = self.state.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (state, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = actions::run(&mut state, action, &progress);
                    (state, result)
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if background {
                    view.background = false;
                    view.refreshing = None;
                    view.state = state;
                    view.selected
                        .retain(|id| view.state.records.contains_key(id));
                    if prepare {
                        view.cycle = result.is_ok().then(|| actions::RefreshBatch::new(&view.state, manual));
                        // A click during the initial NAS scan should not query that account twice.
                        if let Some(batch)=&mut view.cycle {
                            view.pending.retain(|job| !matches!(job,Action::Refresh(Some(k)) if batch.prioritize(k)));
                        }
                    }
                    if row {
                        let subscription_failed = target
                            .as_ref()
                            .and_then(|id| view.state.usage.get(id))
                            .is_some_and(|u| u.subscription_error);
                        if let Some(batch) = &mut view.cycle {
                            batch.finish_row(result.is_err(), subscription_failed);
                        }
                    }
                    if view.panel == Panel::Detail && target.as_ref() == Some(&view.note_id) {
                        view.feedback = match &result {
                            Ok(text) | Err(text) => text.clone(),
                        };
                    }
                    if let Err(error) = result {
                        if view.panel != Panel::Progress && (!row || !view.cycle.as_ref().is_some_and(|b| b.manual)) {
                            view.message = error;
                            view.notice_until = now() + 8;
                        }
                    }
                    if let Some(t) = &mut view.tray {
                        t.update(&view.state);
                    }
                    view.advance(cx);
                    return;
                }
                view.busy = false;
                if progress_login {
                    view.login = None;
                    view.login_display = None;
                }
                view.refreshing = None;
                view.notice_until = if result.is_err() {
                    now() + 12
                } else if feedback {
                    now() + 5
                } else {
                    0
                };
                view.state = state;
                if old_dark != view.state.settings.dark {
                    theme(view.state.settings.dark, cx);
                }
                view.selected
                    .retain(|id| view.state.records.contains_key(id));
                if switching {
                    view.failed = result.is_err();
                    if result.is_ok() && actions::sync_due(&view.state)
                        && !view.pending.iter().any(|job| matches!(job, Action::Sync | Action::Tick(true, _)))
                    {
                        view.pull = Instant::now();
                        view.pending.push_back(Action::Tick(true, false));
                    }
                    if result.is_ok() && view.cycle.is_none()
                        && !view.pending.iter().any(|job| matches!(job, Action::Refresh(_) | Action::Quota(_)))
                        && actions::verification_due(&view.state, &view.note_id)
                    {
                        view.pending.push_back(Action::Quota(view.note_id.clone()));
                    }
                    if let Some(p) = &view.progress {
                        view.last_step = p.current();
                    }
                }
                if importing_login {
                    match &result {
                        Ok(_) => view.close(),
                        Err(message) => {
                            view.feedback = message.clone();
                            view.notice_until = 0;
                        }
                    }
                }
                match result {
                    Err(e) => view.message = e,
                    Ok(msg) => view.message = msg,
                }
                if let Some(t) = &mut view.tray {
                    t.update(&view.state);
                }
                view.advance(cx);
            });
        })
        .detach();
    }
    fn login_bar(&self, a: &crate::progress::Login, c: Colors, cx: &mut Ctx) -> Div {
        use crate::progress::LoginPhase::*;
        let phase = a.phase();
        let left = a.remaining();
        let label = match phase {
            Starting => "正在启动授权服务…",
            Waiting => "请在浏览器完成登录",
            BrowserFailed => "浏览器未能打开，请重试",
            Reopen => "正在重新打开浏览器…",
            Cancelled => "正在取消授权…",
            Saving => "授权成功，正在保存并更新额度…",
        };
        let mut status = row()
            .min_w_0()
            .child(
                gpui_component::spinner::Spinner::new()
                    .small()
                    .color(rgb(c.blue).into()),
            )
            .child(div().text_sm().child(label));
        let mut buttons = row().flex_none();
        if !matches!(phase, Cancelled | Saving) {
            status = status.child(muted(format!("剩余 {:02}:{:02}", left / 60, left % 60), c));
            if matches!(phase, Waiting | BrowserFailed | Reopen) {
                buttons = buttons.child(
                    action_button(
                        "reopen",
                        "重新打开浏览器",
                        None,
                        Tone::Soft,
                        c,
                        cx,
                        |v, _, _| {
                            if let Some(a) = &v.login {
                                a.set(Reopen);
                            }
                        },
                    )
                    .unavailable(phase == Reopen),
                );
            }
            buttons = buttons.child(action_button(
                "cancel-login",
                "取消授权",
                None,
                Tone::Danger,
                c,
                cx,
                |v, _, _| {
                    if let Some(a) = &v.login {
                        a.set(Cancelled);
                    }
                },
            ));
        }
        action_bar(c)
            .justify_between()
            .flex_wrap()
            .child(status)
            .child(buttons)
    }
    fn card(
        &self,
        a: &Account,
        first: bool,
        last: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = &a.id;
        let active = self.state.active.as_ref() == Some(id);
        let u = self.state.usage.get(id).cloned().unwrap_or_default();
        let account = id.clone();
        let other = id.clone();
        let plan_name = plan(a, Some(&u)).to_uppercase();
        let (tag, bg, fg) = if u.expired {
            (
                "认证失效",
                if c.dark { 0x502931 } else { 0xffebed },
                if c.dark { 0xffadb4 } else { 0xc63442 },
            )
        } else if plan_name == "FREE" {
            ("FREE", if c.dark { c.button } else { 0xeff1f4 }, c.sub)
        } else {
            (plan_name.as_str(), c.mint, c.accent)
        };
        let mut top = row()
            .when(self.compact, |s| s.gap_1())
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .min_w_0()
                    .id(SharedString::from(format!("account{id}")))
                    .cursor_pointer()
                    .when(self.busy, |s| s.cursor_not_allowed())
                    .hover(move |s| s.text_color(rgb(c.blue)))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        if !v.busy {
                            v.note_id = account.clone();
                            v.open(Panel::Detail, w, cx);
                            cx.notify();
                        }
                    }))
                    .truncate()
                    .text_sm()
                    .when(self.compact, |s| s.text_size(px(13.)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(a.email.clone()),
            )
            .child(
                div()
                    .px_2()
                    .h(px(20.))
                    .flex()
                    .items_center()
                    .rounded_full()
                    .flex_none()
                    .bg(rgb(bg))
                    .text_color(rgb(fg))
                    .text_xs()
                    .child(tag.to_owned()),
            );
        if !u.expired && u.error.is_empty() && u.low() {
            let empty = u.remaining() == Some(0.);
            top = top.child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(rgb(if empty { 0xe5484d } else { 0xd98014 }))
                    .child(if empty {
                        "额度用尽"
                    } else {
                        "额度不足"
                    }),
            );
        }
        let mut controls = row().flex_none().gap_1();
        if active {
            controls = controls.child(
                row()
                    .w(px(60.))
                    .h(px(26.))
                    .justify_center()
                    .gap_1()
                    .rounded_lg()
                    .bg(rgb(c.mint))
                    .text_color(rgb(c.accent))
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(Icon::new(I::Check).small())
                    .child("当前"),
            );
        }
        if a.trashed {
            controls = controls.child(
                job(
                    format!("recover{id}"),
                    "恢复到主页",
                    cx,
                    Action::Recycle(id.clone(), false),
                )
                .unavailable(self.busy),
            );
        } else if u.expired {
            controls = controls.child(
                job(format!("login{id}"), "重新登录", cx, Action::Login)
                    .primary()
                    .unavailable(self.busy),
            );
        } else if !active
            || self.state.last_seen.as_ref() != Some(&crate::models::hash(a.auth_json.to_string()))
        {
            let style = ButtonCustomVariant::new(cx)
                .color(rgb(c.selected).into())
                .foreground(rgb(c.blue).into())
                .hover(rgb(c.button).into())
                .active(rgb(c.line).into());
            controls = controls.child(
                job(format!("switch{id}"), "", cx, Action::Switch(id.clone()))
                    .custom(style)
                    .text_color(rgb(c.blue))
                    .compact()
                    .w(px(if active { 90. } else { 60. }))
                    .h(px(26.))
                    .rounded_lg()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(
                        row()
                            .text_xs()
                            .gap_1()
                            .text_color(rgb(c.blue))
                            .child(Icon::default().path("switcher/switch.svg").small())
                            .child(if active { "重新应用" } else { "切换" }),
                    )
                    .unavailable(self.login.is_some())
                    .tooltip(if active {
                        "重新应用并重启 Codex"
                    } else {
                        "切换并重启 Codex"
                    }),
            );
        }
        let (j, l, m) = (id.clone(), id.clone(), id.clone());
        let mut entries = vec![
            choice("账号详情", move |v, w, cx| {
                v.note_id = other.clone();
                v.open(Panel::Detail, w, cx)
            }),
            choice("编辑备注", move |v, w, cx| {
                v.note_id = j.clone();
                v.open(Panel::Note, w, cx)
            }),
            choice("", |_, _, _| {}),
        ];
        if !a.trashed {
            for (label, direction, disabled) in [
                ("移到顶部", Movement::First, first),
                ("上移", Movement::Up, first),
                ("下移", Movement::Down, last),
                ("移到底部", Movement::Last, last),
            ] {
                let key = id.clone();
                let mut entry = choice(label, move |v, _, cx| {
                    v.run(Action::Move(key.clone(), direction), cx)
                });
                entry.2 = disabled;
                entries.push(entry);
            }
            entries.push(choice("", |_, _, _| {}));
        }
        entries.push(choice("导出账号", move |v, w, cx| {
            v.selected = BTreeSet::from([l.clone()]);
            v.open(Panel::Export, w, cx)
        }));
        if a.trashed {
            let key = id.clone();
            entries.push(choice("恢复到主页", move |v, _, cx| {
                v.run(Action::Recycle(key.clone(), false), cx)
            }));
            entries.push(choice("彻底删除", move |v, _, cx| {
                v.run(Action::Remove(m.clone()), cx)
            }));
        } else {
            entries.push(choice("移入回收站", move |v, _, cx| {
                v.run(Action::Recycle(m.clone(), true), cx)
            }));
        }
        let more = menu(
            Button::new(SharedString::from(format!("more{id}")))
                .ghost()
                .small()
                .icon(I::Ellipsis)
                .unavailable(self.busy),
            entries,
            cx,
        );
        let meta = a.profile();
        if !a.note.is_empty() {
            top = top.child(muted(a.note.clone(), c).truncate());
        }
        let mut card = column()
            .gap_3()
            .p_4()
            .when(self.compact, |s| s.p_3().gap_2())
            .pb(px(if self.compact { 5. } else { 7. }))
            .rounded_xl()
            .bg(rgb(c.card))
            .border_1()
            .border_color(rgb(c.line))
            .child(row().child(top).child(controls));
        if !u.error.is_empty() {
            card = card.child(muted(u.error.clone(), c).text_color(rgb(0xda5353)))
        }
        let updated = if !u.error.is_empty() && u.time > 0 {
            format!("上次成功 {}", clock(u.time))
        } else if u.time > 0 {
            format!("更新于 {}", short_time(u.time))
        } else {
            "尚未刷新".into()
        };
        let spinning = self.refreshing_id(id);
        let icon = Icon::default().path("switcher/refresh.svg");
        let refresh = job(
            format!("refresh{id}"),
            "",
            cx,
            Action::Refresh(Some(id.clone())),
        )
        .ghost()
        .p_0()
        .w(px(36.))
        .h(px(36.))
        .text_color(rgb(c.sub))
        .tooltip("刷新额度")
        .unavailable(self.busy && !spinning);
        let refresh = if spinning {
            Button::new(SharedString::from(format!("spinner{id}")))
                .ghost()
                .p_0()
                .w(px(36.))
                .h(px(36.))
                .child(
                    gpui_component::spinner::Spinner::new()
                        .icon(icon)
                        .color(rgb(c.blue).into())
                        .with_size(px(19.)),
                )
        } else {
            refresh.child(icon.with_size(px(19.)))
        };
        let muted_color = if self.state.settings.dark {
            c.sub
        } else {
            0x747b85
        };
        card.child(
            row()
                .gap_5()
                .when(self.compact, |s| s.gap_2())
                .child(quotas(&u, c, self.compact).flex_1().min_w_0())
                .child(refresh),
        )
        .child(
            row()
                .justify_between()
                .border_t_1()
                .border_color(rgb(if self.state.settings.dark {
                    c.line
                } else {
                    0xedf0f3
                }))
                .pt(px(4.))
                .text_xs()
                .text_color(rgb(muted_color))
                .child(div().min_w_0().child(subscription(a, &u, &meta)))
                .child(row().flex_none().gap(px(6.)).child(updated).child(more)),
        )
    }
}
fn short_time(t: i64) -> String {
    clock(t)
        .split_whitespace()
        .last()
        .unwrap_or_default()
        .to_string()
}
impl Render for Main {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = window.viewport_size();
        let short = size.height < px(390.);
        self.compact = short || size.width < px(740.);
        let s = &self.state;
        let c = Colors::new(s.settings.dark);
        let shell = column().gap_0().size_full().text_color(rgb(c.ink)).child(
            gpui_component::TitleBar::new()
                .bg(rgb(if s.settings.dark { c.base } else { 0xf9fafb }))
                .border_color(rgb(c.base))
                .child(
                    row()
                        .pl_2()
                        .gap_2()
                        .child(
                            Icon::default()
                                .path("switcher/terminal.svg")
                                .with_size(px(21.))
                                .text_color(rgb(if s.settings.dark { 0xffffff } else { c.ink })),
                        )
                        .child(div().text_xs().child("Codex Switcher")),
                ),
        );
        let mut side = column()
            .gap_1()
            .w(px(if self.compact { 136. } else { 160. }))
            .h_full()
            .flex_none()
            .px_2()
            .pt_2()
            .pb_1()
            .bg(rgb(c.base));
        for (p, icon, label) in [
            (Panel::Home, I::LayoutDashboard, "主页"),
            (Panel::Trash, I::Inbox, "回收站"),
            (Panel::Import, I::ArrowDown, "导入账号"),
            (Panel::Choose, I::ArrowUp, "导出账号"),
            (Panel::Settings, I::Settings, "设置"),
        ] {
            let selected = self.panel == p
                || (p == self.origin
                    && matches!(self.panel, Panel::Detail | Panel::Progress | Panel::Note))
                || (p == Panel::Choose && self.panel == Panel::Export);
            side = side.child(
                row()
                    .id(("nav", p as usize))
                    .px_3()
                    .h(px(if !p.list() {
                        if short {
                            26.
                        } else {
                            30.
                        }
                    } else if short {
                        30.
                    } else {
                        38.
                    }))
                    .rounded_lg()
                    .cursor_pointer()
                    .when(self.busy || self.testing, |s| s.cursor_not_allowed())
                    .when(selected, |s| {
                        s.bg(rgb(if c.base == 0xfafafb {
                            0xedeeef
                        } else {
                            c.selected
                        }))
                        .text_color(rgb(c.ink))
                        .font_weight(FontWeight::SEMIBOLD)
                    })
                    .hover(move |s| s.bg(rgb(c.button)))
                    .child(Icon::new(icon).small())
                    .child(label)
                    .on_click(cx.listener(move |v, _, w, cx| {
                        if v.testing || v.busy || v.panel == p {
                            return;
                        }
                        v.origin = if p == Panel::Trash { p } else { Panel::Home };
                        if p.list() {
                            v.close()
                        } else {
                            if p == Panel::Choose {
                                v.selected.clear();
                            }
                            v.open(p, w, cx);
                        }
                        cx.notify();
                    })),
            );
            if p == Panel::Trash {
                let locked = self.busy || self.testing;
                let refreshing = self.cycle.is_some()
                    || self
                        .pending
                        .iter()
                        .any(|a| matches!(a, Action::Refresh(None)));
                let refresh = job(
                    "refresh".into(),
                    if refreshing {
                        "刷新中…"
                    } else {
                        "刷新全部"
                    },
                    cx,
                    Action::Refresh(None),
                )
                .icon(Icon::default().path("switcher/refresh.svg"))
                .ghost()
                .w_full()
                .h(px(if short { 30. } else { 38. }))
                .justify_start()
                .px_3()
                .text_sm()
                .tooltip("仅刷新主页账号")
                .loading(refreshing)
                .loading_icon(Icon::default().path("switcher/refresh.svg"))
                .unavailable(locked && !refreshing)
                .when(refreshing, |b| b.cursor_default());
                side = side.child(refresh).child(div().flex_1());
            }
        }
        let online = !s.settings.endpoint.is_empty();
        let (status, shade) = if !online {
            ("本地模式".into(), c.sub)
        } else if s.sync_info.starts_with("已同步") {
            (format!("已同步 {}", short_time(s.last_sync)), c.accent)
        } else if s.sync_info.is_empty() {
            ("等待同步".into(), c.sub)
        } else {
            ("同步异常".into(), 0xe18521)
        };
        side = side.child(
            row()
                .gap_1()
                .px_1()
                .pt_1()
                .pb_0()
                .mt_1()
                .border_t_1()
                .border_color(rgb(c.line))
                .child(div().size(px(7.)).rounded_full().bg(rgb(shade)))
                .child(muted(status, c).flex_1())
                .child(
                    job("sync".into(), "", cx, Action::Sync)
                        .ghost()
                        .icon(Icon::default().path("switcher/refresh.svg"))
                        .tooltip(format!("立即同步  {}", s.sync_info))
                        .unavailable(!online || self.busy || self.testing),
                ),
        );
        let page = row()
            .relative()
            .gap_0()
            .flex_1()
            .w_full()
            .min_h_0()
            .text_sm()
            .bg(rgb(c.base))
            .text_color(rgb(c.ink))
            .child(side);
        let surface = div()
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .rounded_tl(px(12.))
            .border_t_1()
            .border_l_1()
            .border_color(rgb(if s.settings.dark { c.line } else { 0xf6f6f6 }))
            .bg(rgb(if s.settings.dark && !self.panel.inline() {
                0x191f29
            } else {
                c.card
            }));
        if self.panel.inline() {
            return shell.child(page.child(surface.child(self.dialog(c, cx))));
        }
        let root = column()
            .flex_1()
            .min_w_0()
            .h_full()
            .p_4()
            .gap_3()
            .when(self.compact, |s| s.p_2().gap_2());
        let trash = self.panel == Panel::Trash;
        let items = s.ordered(trash);
        let total = items.len();
        let mut list = div()
            .id(if trash { "recycled" } else { "accounts" })
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        if items.is_empty() {
            list = list.child(
                column()
                    .h_full()
                    .justify_center()
                    .items_center()
                    .text_color(rgb(c.sub))
                    .child(if trash {
                        "回收站为空"
                    } else {
                        "添加第一个 Codex 账号"
                    })
                    .child(if trash {
                        "从主页移除的账号会显示在这里"
                    } else {
                        "从左侧「导入账号」登录或导入备份，也可以在设置中接入 WebDAV"
                    }),
            );
        }
        for (i, a) in items.into_iter().enumerate() {
            list = list.child(
                div()
                    .pb_3()
                    .child(self.card(a, i == 0, i + 1 == total, c, cx)),
            );
        }
        let mut root = root.child(list);
        if let Some(a) = &self.login {
            root = root.child(self.login_bar(a, c, cx));
        } else if (self.notice_until > 0 || (self.busy && self.refreshing.is_none()))
            && !self.message.is_empty()
        {
            root = root.child(
                row()
                    .flex_none()
                    .border_t_1()
                    .border_color(rgb(c.line))
                    .pt_2()
                    .child(div().flex_1().min_w_0().child(self.message.clone()))
                    .when(!self.busy, |bar| {
                        bar.child(
                            btn("dismiss", "", cx, |v, _, _| v.notice_until = 0)
                                .icon(I::Close)
                                .ghost(),
                        )
                    }),
            );
        }
        let mut page = page.child(surface.child(root));
        if !self.panel.list() {
            page = page.child(self.dialog(c, cx));
        }
        shell.child(page)
    }
}
