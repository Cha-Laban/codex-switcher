use super::*;
use crate::models::Result as Outcome;
use rfd::FileDialog;
const URL: &str = "";
const DIR: &str = "/CodexSwitcher/";

fn line(label: &'static str, control: impl IntoElement) -> Div {
    row()
        .gap_4()
        .child(div().w(px(133.)).flex_none().child(label))
        .child(div().flex_1().min_w_0().child(control))
}
fn toggle(
    id: &'static str,
    label: &'static str,
    value: bool,
    cx: &mut Ctx,
    change: fn(&mut Main, bool),
) -> Div {
    let switch = Switch::new(id)
        .cursor_pointer()
        .checked(value)
        .on_click(cx.listener(move |v, b: &bool, _, cx| {
            change(v, *b);
            cx.notify();
        }));
    if id == "overwrite" {
        row()
            .justify_between()
            .h(px(32.))
            .child(label)
            .child(switch)
    } else {
        line(label, row().h(px(32.)).child(switch))
    }
}
fn changed(a: &Settings, b: &Settings) -> bool {
    a.endpoint != b.endpoint
        || a.folder != b.folder
        || a.username != b.username
        || a.password != b.password
}
impl Main {
    fn value(&self, i: usize, cx: &App) -> String {
        self.fields[i].read(cx).value().to_string()
    }
    pub(super) fn close(&mut self) {
        self.progress = None;
        self.queued = None;
        self.panel = self.origin;
        self.fields.clear();
        self.feedback.clear();
        self.export = None;
        self.files.clear();
        self.batch = Batch::default();
        self.verified = false;
        self.show_pass = false;
        self.draft = Settings::default();
    }
    pub(super) fn open(&mut self, p: Panel, w: &mut Window, cx: &mut Ctx) {
        if self.busy || self.testing {
            return;
        }
        self.close();
        self.panel = p;
        match p {
            Panel::Settings => {
                self.draft = self.state.settings.clone();
                let d = &self.draft;
                let local = d.endpoint.is_empty();
                let folder = if local && d.folder.is_empty() {
                    DIR
                } else {
                    &d.folder
                };
                self.fields = vec![
                    field(
                        if local { URL } else { &d.endpoint },
                        "https://",
                        false,
                        false,
                        w,
                        cx,
                    ),
                    field(folder, DIR, false, false, w, cx),
                    field(&d.username, "WebDAV 用户名", false, false, w, cx),
                    field(
                        "",
                        if d.password.is_empty() {
                            "WebDAV 密码"
                        } else {
                            "已保存，留空保留"
                        },
                        true,
                        false,
                        w,
                        cx,
                    ),
                    field(&d.sync_minutes.to_string(), "5", false, false, w, cx),
                    field(&d.refresh_minutes.to_string(), "15", false, false, w, cx),
                ];
            }
            Panel::Import => {
                self.tab = ImportTab::Browser;
                self.overwrite = true;
                self.fields = vec![
                    field("", "粘贴单个账号或 JSON 数组", false, true, w, cx),
                    field("", "加密文件密码", true, false, w, cx),
                ];
            }
            Panel::Export => {
                let mut items = self
                    .selected
                    .iter()
                    .filter_map(|id| self.state.records.get(id).cloned())
                    .collect::<Vec<_>>();
                if items.is_empty() {
                    self.panel = Panel::Choose;
                    return;
                }
                items.sort_by_key(|a| {
                    (
                        self.state.active.as_ref() != Some(&a.id),
                        a.position,
                        !a.pinned,
                        a.email.clone(),
                    )
                });
                self.export = Some(Export::new(items));
                self.fields = vec![
                    field("", "设置备份密码", true, false, w, cx),
                    field("", "再次输入密码", true, false, w, cx),
                ];
            }
            Panel::Note => {
                self.fields = vec![field(
                    &self.state.records[&self.note_id].note,
                    "填写账号备注",
                    false,
                    false,
                    w,
                    cx,
                )];
            }
            _ => {}
        }
        for (i, input) in self.fields.iter().enumerate() {
            cx.subscribe(input, move |v, _, e: &InputEvent, cx| {
                if !matches!(e, InputEvent::Change) {
                    return;
                }
                if v.panel == Panel::Settings && i < 4 {
                    v.verified = false;
                    v.feedback.clear();
                }
                if v.panel == Panel::Import && i == 0 && v.tab == ImportTab::Json {
                    let text = v.value(0, cx);
                    v.batch = Batch::default();
                    if !text.trim().is_empty() {
                        v.batch.parse(text.as_bytes());
                    }
                }
                cx.notify();
            })
            .detach();
        }
        cx.notify();
    }
    fn connection(&self, cx: &App) -> Outcome<Settings> {
        let mut cfg = self.draft.clone();
        cfg.endpoint = self.value(0, cx).trim().to_owned();
        cfg.folder = self.value(1, cx).trim().to_owned();
        cfg.username = self.value(2, cx).trim().to_owned();
        let pass = self.value(3, cx);
        if cfg.endpoint.is_empty() {
            cfg.endpoint.clear();
            cfg.username.clear();
            cfg.password.clear();
            cfg.auto = false;
            return Ok(cfg);
        }
        if !pass.is_empty()
            || cfg.endpoint != self.draft.endpoint
            || cfg.username != self.draft.username
        {
            cfg.password = pass;
        }
        if cfg.username.is_empty() || cfg.password.is_empty() {
            return Err("请填写用户名和密码，更换地址或用户名后需重新输入密码".into());
        }
        Ok(cfg)
    }
    fn test(&mut self, cx: &mut Ctx) {
        let cfg = match self.connection(cx) {
            Ok(cfg) if !cfg.endpoint.is_empty() => cfg,
            Ok(_) => {
                self.feedback = "请填写地址、用户名和密码".into();
                return;
            }
            Err(e) => {
                self.feedback = e;
                return;
            }
        };
        if cfg.endpoint.starts_with("http:")
            && crate::dialogs::confirm("此地址会通过 HTTP 明文发送密码。继续测试吗？").is_err()
        {
            return;
        }
        self.testing = true;
        self.verified = false;
        self.feedback = "正在测试读写与删除…".into();
        cx.spawn(async move |this, cx| {
            let (cfg, result) = cx
                .background_executor()
                .spawn(async move {
                    let r = crate::nas::test(&cfg);
                    (cfg, r)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.testing = false;
                if v.panel == Panel::Settings && v.connection(cx).is_ok_and(|d| !changed(&cfg, &d))
                {
                    match result {
                        Ok(()) => {
                            v.verified = true;
                            v.feedback = "连接成功，目录可读写".into()
                        }
                        Err(e) => v.feedback = e,
                    }
                } else {
                    v.feedback.clear();
                }
                cx.notify();
            });
        })
        .detach()
    }
    fn save_settings(&mut self, cx: &mut Ctx) {
        let mut cfg = match self.connection(cx) {
            Ok(cfg) => cfg,
            Err(e) => {
                self.feedback = e;
                return;
            }
        };
        if !cfg.endpoint.is_empty() && changed(&cfg, &self.state.settings) && !self.verified {
            self.feedback = "请先测试连接".into();
            return;
        }
        cfg.sync_minutes = self.value(4, cx).trim().parse().unwrap_or(0);
        cfg.refresh_minutes = self.value(5, cx).trim().parse().unwrap_or(u64::MAX);
        if !(1..=1440).contains(&cfg.sync_minutes) || cfg.refresh_minutes > 1440 {
            self.feedback = "同步间隔限 1–1440 分钟，刷新间隔限 0–1440 分钟".into();
            return;
        }
        if !cfg.endpoint.is_empty()
            && (changed(&cfg, &self.state.settings) || (cfg.auto && !self.state.settings.auto))
        {
            let warning = if cfg.endpoint.starts_with("http:") {
                "WebDAV 同步会把完整明文账号凭据写入你指定的服务器。HTTP 还会明文传输数据，请仅使用你控制的私有目录；建议 HTTPS。确认启用？"
            } else {
                "WebDAV 同步会把完整明文账号凭据写入你指定的服务器。请只使用你控制的私有 HTTPS 目录，不要共享远程文件。确认启用？"
            };
            if crate::dialogs::confirm(warning).is_err() {
                return;
            }
        }
        self.close();
        self.run(Action::SaveSettings(cfg), cx);
    }
    fn settings_ui(&self, c: Colors, cx: &mut Ctx) -> (Div, Div) {
        let ready = self.connection(cx).is_ok_and(|d| {
            d.endpoint.is_empty() || !changed(&d, &self.state.settings) || self.verified
        });
        let d = &self.draft;
        let body = column()
            .gap_3()
            .child(self.update_ui(c, cx))
            .child(div().h(px(1.)).bg(rgb(c.line)))
            .child(muted("通用", c))
            .child(toggle("dark", "深色模式", d.dark, cx, |v, b| {
                v.draft.dark = b
            }))
            .child(toggle(
                "startup",
                "开机自启动",
                d.startup,
                cx,
                |v, b| v.draft.startup = b,
            ))
            .child(line(
                "刷新间隔（分钟）",
                row()
                    .child(div().w(px(98.)).child(Input::new(&self.fields[5])))
                    .child(muted("0 表示关闭", c)),
            ))
            .child(div().h(px(1.)).bg(rgb(c.line)))
            .child(muted("WebDAV 同步", c))
            .child(line("WebDAV 地址", Input::new(&self.fields[0])))
            .child(line("远程目录", Input::new(&self.fields[1])))
            .child(line("用户名", Input::new(&self.fields[2])))
            .child(line(
                "密码",
                Input::new(&self.fields[3]).suffix(
                    btn("show-pass", "", cx, |v, w, cx| {
                        v.show_pass = !v.show_pass;
                        v.fields[3].update(cx, |i, cx| i.set_masked(!v.show_pass, w, cx));
                    })
                    .ghost()
                    .icon(if self.show_pass { I::EyeOff } else { I::Eye }),
                ),
            ))
            .child(line(
                "",
                row()
                    .child(
                        action_button(
                            "test",
                            "测试连接",
                            None,
                            Tone::Neutral,
                            c,
                            cx,
                            |v, _, cx| v.test(cx),
                        )
                        .w(px(98.))
                        .loading(self.testing)
                        .unavailable(self.testing || self.busy),
                    )
                    .child(
                        muted(
                            if self.feedback.is_empty() {
                                if ready {
                                    "未更改连接"
                                } else {
                                    "等待测试"
                                }
                            } else {
                                &self.feedback
                            },
                            c,
                        )
                        .flex_1()
                        .text_color(rgb(if self.verified {
                            c.accent
                        } else if self.feedback.is_empty() || self.testing {
                            c.sub
                        } else {
                            0xe05252
                        })),
                    ),
            ))
            .child(toggle("auto", "自动同步", d.auto, cx, |v, b| {
                v.draft.auto = b
            }))
            .child(line(
                "同步间隔（分钟）",
                div().w(px(98.)).child(Input::new(&self.fields[4])),
            ))
            .child(muted(
                "账号 JSON 含完整登录凭据，务必使用自有、私有 HTTPS 目录。默认不连接；清空地址关闭同步。",
                c,
            ));
        let body = body.when(self.state.rollback.is_some(), |s| {
            s.child(line(
                "登录备份",
                row().child(
                    action_button(
                        "restore",
                        "恢复登录",
                        Some(Icon::new(I::Undo)),
                        Tone::Warning,
                        c,
                        cx,
                        |v, _, cx| {
                            v.close();
                            v.run(Action::Restore, cx)
                        },
                    )
                    .w(px(98.))
                    .unavailable(self.testing || self.busy),
                ),
            ))
        });
        (
            body,
            row().child(
                action_button("save", "保存", None, Tone::Primary, c, cx, |v, _, cx| {
                    v.save_settings(cx)
                })
                .unavailable(!ready || self.testing),
            ),
        )
    }
    fn load_files(&mut self, paths: Vec<PathBuf>, cx: &mut Ctx) {
        self.tab = ImportTab::Files;
        self.files = paths;
        self.batch = Batch::files(&self.files, &self.value(1, cx));
        cx.notify()
    }
    fn import_ui(&self, c: Colors, cx: &mut Ctx) -> (Div, Div) {
        let mut tabs = row().flex_wrap();
        for (tab, label) in [
            (ImportTab::Browser, "浏览器授权"),
            (ImportTab::Json, "粘贴 JSON"),
            (ImportTab::Files, "文件导入"),
            (ImportTab::Capture, "捕获当前"),
        ] {
            let b = btn(
                format!("imp{}", tab as usize),
                label,
                cx,
                move |v, _, cx| {
                    if v.busy || v.tab == tab {
                        return;
                    }
                    v.feedback.clear();
                    v.tab = tab;
                    v.batch = Batch::default();
                    if tab == ImportTab::Json {
                        let text = v.value(0, cx);
                        if !text.trim().is_empty() {
                            v.batch.parse(text.as_bytes())
                        }
                    }
                    if tab == ImportTab::Files {
                        v.load_files(v.files.clone(), cx)
                    }
                },
            )
            .unavailable(self.busy);
            tabs = tabs.child(if self.tab == tab {
                b.primary()
            } else {
                b.ghost()
            });
        }
        let mut body = column().gap_3().child(tabs);
        if self.tab == ImportTab::Browser {
            let mut login = column()
                .gap_3()
                .items_center()
                .justify_center()
                .py_6()
                .when(self.compact, |s| s.py_1().gap_1())
                .when(!self.compact, |s| {
                    s.child(
                        div()
                            .rounded_full()
                            .bg(rgb(c.selected))
                            .text_color(rgb(c.blue))
                            .p_3()
                            .child(Icon::new(I::Globe).with_size(px(24.))),
                    )
                })
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("使用 ChatGPT 账号登录"),
                )
                .child(muted("在浏览器完成授权后，应用会添加账号并刷新额度。", c));
            if self.login.is_none() {
                login = login.child(
                    Button::new("browser-login")
                        .primary()
                        .icon(I::ExternalLink)
                        .label("使用浏览器登录")
                        .unavailable(self.busy)
                        .on_click(cx.listener(|v, _, _, cx| v.run(Action::Login, cx))),
                );
            }
            return (body.child(login), row());
        }
        if self.tab == ImportTab::Capture {
            return (
                body.child(muted(
                    "读取这台电脑上 Codex 当前的 ChatGPT 登录，并保存到账户列表。",
                    c,
                )),
                row().child(action_button(
                    "capture",
                    "捕获当前",
                    None,
                    Tone::Primary,
                    c,
                    cx,
                    |v, _, cx| {
                        v.close();
                        v.run(Action::Capture, cx)
                    },
                )),
            );
        }
        if self.tab == ImportTab::Json {
            body = body
                .child(
                    row()
                        .child("JSON 内容")
                        .child(div().flex_1())
                        .child(
                            btn("paste", "粘贴", cx, |v, w, cx| {
                                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text())
                                {
                                    v.fields[0].update(cx, |i, cx| i.set_value(text, w, cx));
                                } else {
                                    v.feedback = "剪贴板没有文本".into();
                                }
                            })
                            .ghost()
                            .icon(I::Copy),
                        )
                        .child(
                            btn("clear", "清空", cx, |v, w, cx| {
                                v.fields[0].update(cx, |i, cx| i.set_value("", w, cx));
                                v.feedback.clear();
                            })
                            .ghost(),
                        ),
                )
                .child(Input::new(&self.fields[0]).h(px(168.)))
                .child(muted(
                    "支持 CC Switch 账号库、Cockpit Tools、ai-switcher 和 auth.json",
                    c,
                ));
        } else {
            let target = column()
                .bg(rgb(c.base))
                .rounded_lg()
                .p_5()
                .items_center()
                .on_drop(cx.listener(|v, paths: &ExternalPaths, _, cx| {
                    v.load_files(paths.paths().to_vec(), cx)
                }))
                .child(Icon::new(I::FolderOpen))
                .child("拖放 JSON 或加密备份到这里")
                .child(muted(
                    "CC Switch 请选择 codex_oauth_auth.json，非 SQL 备份",
                    c,
                ))
                .child(btn("files", "选择文件", cx, |v, _, cx| {
                    if let Some(files) = FileDialog::new()
                        .add_filter("账号备份", &["json", "enc"])
                        .pick_files()
                    {
                        v.load_files(files, cx);
                    }
                }));
            body = body.child(target);
            for path in &self.files {
                body = body.child(muted(
                    path.file_name().unwrap_or_default().to_string_lossy(),
                    c,
                ));
            }
            if self
                .files
                .iter()
                .any(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("enc")))
            {
                body = body.child(
                    row()
                        .child(div().flex_1().child(Input::new(&self.fields[1])))
                        .child(btn("unlock", "解析备份", cx, |v, _, cx| {
                            v.load_files(v.files.clone(), cx)
                        })),
                );
            }
        }
        let b = &self.batch;
        let existing = b
            .rows
            .keys()
            .filter(|id| self.state.records.contains_key(*id))
            .count();
        body = body.child(div().h(px(1.)).bg(rgb(c.line))).child(format!(
            "新增 {}    {} {}    批内重复 {}    异常 {}",
            b.rows.len() - existing,
            if self.overwrite { "替换" } else { "跳过" },
            existing,
            b.duplicates,
            b.invalid
        ));
        if !b.error.is_empty() {
            body = body.child(muted(b.error.clone(), c).text_color(rgb(0xe05252)));
        }
        if b.rows.values().any(Account::needs_access) {
            body=body.child(muted("CC Switch 账号库不含访问令牌。确认后将通过 Codex 更新凭据，原应用可能需要重新登录。",c));
        }
        for a in b.rows.values() {
            body = body.child(
                row()
                    .child(muted(a.label(), c))
                    .child(div().flex_1())
                    .child(muted(
                        if self.state.records.contains_key(&a.id) {
                            if self.overwrite {
                                "替换"
                            } else {
                                "跳过"
                            }
                        } else {
                            "新增"
                        },
                        c,
                    )),
            );
        }
        if existing > 0 {
            body = body.child(toggle(
                "overwrite",
                "替换已有账号，保留本机备注和排序（关闭时跳过）",
                self.overwrite,
                cx,
                |v, b| v.overwrite = b,
            ));
        }
        let submit = action_button(
            "commit-import",
            "确认导入",
            None,
            Tone::Primary,
            c,
            cx,
            |v, _, cx| {
                let batch = std::mem::take(&mut v.batch);
                let a = Action::Import(batch.rows, v.overwrite, batch.duplicates, batch.invalid);
                v.close();
                v.run(a, cx);
            },
        )
        .unavailable(b.rows.is_empty());
        (body, row().child(submit))
    }
    fn choose_ui(&self, c: Colors, cx: &mut Ctx) -> (Div, Div) {
        let mut body = column().child(
            row()
                .child(format!("已选择 {} 个账号", self.selected.len()))
                .child(div().flex_1())
                .child(
                    btn("select", "全选", cx, |v, _, _| {
                        v.selected = v
                            .state
                            .ordered(false)
                            .into_iter()
                            .map(|a| a.id.clone())
                            .collect()
                    })
                    .ghost(),
                )
                .child(btn("clear", "清空", cx, |v, _, _| v.selected.clear()).ghost()),
        );
        for a in self.state.ordered(false) {
            let key = a.id.clone();
            let checked = self.selected.contains(&key);
            body = body.child(
                row()
                    .id(SharedString::from(key.clone()))
                    .px_3()
                    .py_3()
                    .rounded_lg()
                    .cursor_pointer()
                    .bg(rgb(if checked { c.selected } else { c.base }))
                    .when(checked, |s| s.text_color(rgb(c.blue)))
                    .hover(move |s| s.bg(rgb(c.button)))
                    .child(
                        Icon::new(if checked {
                            I::CircleCheck
                        } else {
                            I::CircleUser
                        })
                        .small(),
                    )
                    .child(a.label())
                    .child(div().flex_1())
                    .child(muted(a.note.clone(), c))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        if !v.selected.remove(&key) {
                            v.selected.insert(key.clone());
                        }
                        cx.notify();
                    })),
            );
        }
        if self.state.ordered(false).is_empty() {
            body = body.child(muted("暂无可导出的账号", c));
        }
        (
            body,
            row().child(
                action_button(
                    "next",
                    "预览导出",
                    None,
                    Tone::Primary,
                    c,
                    cx,
                    |v, w, cx| v.open(Panel::Export, w, cx),
                )
                .unavailable(self.selected.is_empty()),
            ),
        )
    }
    fn export_ui(&self, c: Colors, cx: &mut Ctx) -> (Div, Div) {
        let e = self.export.as_ref().unwrap();
        let mut formats = vec![Format::Cockpit, Format::CcSwitch, Format::Backup];
        if e.items.len() == 1 {
            formats.insert(1, Format::Auth);
        }
        let selector = menu(
            Button::new("format")
                .cursor_pointer()
                .label(e.format.label())
                .icon(I::ChevronDown)
                .small(),
            formats
                .into_iter()
                .map(|f| {
                    choice(f.label(), move |v, _, _| {
                        if let Some(e) = v.export.as_mut() {
                            e.change(f);
                            v.feedback.clear();
                        }
                    })
                })
                .collect(),
            cx,
        );
        let mut body = column().gap_3().child(
            row()
                .child(format!("已选择 {} 个账号", e.items.len()))
                .child(
                    btn("choose", "重新选择", cx, |v, w, cx| {
                        v.open(Panel::Choose, w, cx)
                    })
                    .ghost(),
                )
                .child(div().flex_1())
                .child(muted("导出格式", c))
                .child(selector),
        );
        let mut footer = row();
        if !e.error.is_empty() {
            return (
                body.child(muted(e.error.clone(), c).text_color(rgb(0xe05252))),
                footer,
            );
        }
        if e.format == Format::CcSwitch {
            body = body.child(muted(
                "仅导出 Codex OAuth 账号库。请另存为新文件，避免覆盖 CC Switch 原有账号。",
                c,
            ));
        }
        if e.format == Format::Backup {
            body = body
                .child(muted(e.preview(), c))
                .child(Input::new(&self.fields[0]))
                .child(Input::new(&self.fields[1]));
        } else {
            let mut code = column()
                .gap_0()
                .font_family("Consolas")
                .text_xs()
                .text_color(rgb(c.ink))
                .w_full();
            for line in e.preview().lines() {
                let chars: Vec<_> = line.chars().collect();
                for part in chars.chunks(74) {
                    code = code.child(div().child(part.iter().collect::<String>()));
                }
            }
            body = body
                .child(
                    row().child("JSON 内容").child(div().flex_1()).child(
                        btn(
                            "reveal",
                            if e.reveal {
                                "隐藏原文"
                            } else {
                                "显示原文"
                            },
                            cx,
                            |v, _, _| {
                                let e = v.export.as_mut().unwrap();
                                e.reveal = !e.reveal;
                            },
                        )
                        .ghost()
                        .icon(if e.reveal { I::EyeOff } else { I::Eye }),
                    ),
                )
                .child(
                    div()
                        .id("preview")
                        .h(px(260.))
                        .bg(rgb(c.base))
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(c.line))
                        .p_3()
                        .overflow_y_scroll()
                        .child(code),
                )
                .child(muted("复制和导出均包含完整登录凭据，请勿分享给他人。", c));
            footer = footer.child(action_button(
                "copy",
                if self.feedback == "已复制完整 JSON" {
                    "已复制"
                } else {
                    "复制 JSON"
                },
                Some(Icon::new(if self.feedback == "已复制完整 JSON" {
                    I::Check
                } else {
                    I::Copy
                })),
                Tone::Soft,
                c,
                cx,
                |v, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        v.export.as_ref().unwrap().full.clone(),
                    ));
                    v.feedback = "已复制完整 JSON".into();
                },
            ));
        }
        if let Some(path) = &e.saved {
            body = body.child(muted(path.to_string_lossy(), c)).child(
                row()
                    .child(
                        btn("path", "复制路径", cx, |v, _, cx| {
                            if let Some(path) = v.export.as_ref().and_then(|e| e.saved.as_ref()) {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    path.to_string_lossy().into_owned(),
                                ));
                                v.feedback = "路径已复制".into();
                            }
                        })
                        .ghost()
                        .icon(I::Copy),
                    )
                    .child(
                        btn("folder", "打开所在文件夹", cx, |v, _, _| {
                            if let Some(dir) = v
                                .export
                                .as_ref()
                                .and_then(|e| e.saved.as_ref())
                                .and_then(|p| p.parent())
                            {
                                if open::that(dir).is_err() {
                                    v.feedback = "无法打开目录".into();
                                }
                            }
                        })
                        .ghost()
                        .icon(I::FolderOpen),
                    ),
            );
        }
        footer = footer.child(action_button(
            "save-file",
            "导出文件",
            Some(Icon::new(I::ArrowDown)),
            Tone::Primary,
            c,
            cx,
            |v, _, cx| {
                let pass = v.value(0, cx);
                let confirm = v.value(1, cx);
                let e = v.export.as_mut().unwrap();
                if e.format == Format::Backup && (pass.is_empty() || pass != confirm) {
                    v.feedback = "请填写两次相同的密码".into();
                    return;
                }
                let filename = match e.format {
                    Format::CcSwitch => "codex_oauth_auth.json",
                    Format::Cockpit => "accounts.json",
                    Format::Backup => "accounts.enc",
                    Format::Auth => "auth.json",
                };
                if let Some(path) = FileDialog::new().set_file_name(filename).save_file() {
                    match e.save(&path, &pass) {
                        Ok(()) => {
                            e.saved = Some(path);
                            v.feedback = "文件已导出".into()
                        }
                        Err(err) => v.feedback = err,
                    }
                }
            },
        ));
        (body, footer)
    }
    pub(super) fn dialog(&self, c: Colors, cx: &mut Ctx) -> impl IntoElement {
        let (title, (body, footer)) = match self.panel {
            Panel::Settings => ("设置", self.settings_ui(c, cx)),
            Panel::Import => ("导入账号", self.import_ui(c, cx)),
            Panel::Choose => ("选择要导出的账号", self.choose_ui(c, cx)),
            Panel::Export => ("导出账号", self.export_ui(c, cx)),
            Panel::Note => (
                "编辑备注",
                (
                    column().child(Input::new(&self.fields[0])),
                    row().child(action_button(
                        "save-note",
                        "保存",
                        None,
                        Tone::Primary,
                        c,
                        cx,
                        |v, _, cx| {
                            let a = Action::Note(v.note_id.clone(), v.value(0, cx));
                            v.close();
                            v.run(a, cx);
                        },
                    )),
                ),
            ),
            Panel::Progress => ("切换 Codex 账号", self.progress_ui(c, cx)),
            Panel::Detail => ("账号详情", self.detail_ui(c, cx)),
            Panel::Home | Panel::Trash => unreachable!(),
        };
        let inline = self.panel.inline();
        let mut modal = column()
            .gap_4()
            .when(!inline, |s| {
                s.rounded_xl().border_1().border_color(rgb(c.line))
            })
            .when(!inline, |s| s.shadow_lg())
            .when(!inline, |s| s.bg(rgb(c.card)))
            .when(inline, |s| s.size_full())
            .when(!inline, |s| {
                s.w(px(650.)).max_w(relative(0.96)).max_h(relative(0.92))
            })
            .p_4()
            .when(self.compact, |s| s.p_2().gap_2())
            .child(
                row()
                    .flex_none()
                    .justify_between()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        btn("close", "", cx, |v, _, _| v.close())
                            .ghost()
                            .icon(I::Close)
                            .unavailable(self.testing || self.busy),
                    ),
            )
            .child(
                div()
                    .id((
                        "dialog-body",
                        if self.panel == Panel::Import {
                            100 + self.tab as usize
                        } else {
                            self.panel as usize
                        },
                    ))
                    .when(inline, |s| s.flex_1())
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body.px_1().py_1()),
            );
        let bar = if let Some(attempt) = &self.login {
            self.login_bar(attempt, c, cx)
        } else if self.panel == Panel::Detail {
            action_bar(c).child(footer)
        } else {
            let browser = self.panel == Panel::Import && self.tab == ImportTab::Browser;
            let mut bar = action_bar(c);
            if !self.feedback.is_empty() && self.panel != Panel::Settings {
                bar = bar.child(
                    row()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .text_color(rgb(c.sub))
                        .child(Icon::new(I::Info).small())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(13.))
                                .child(self.feedback.clone()),
                        ),
                );
            }
            let label = if browser || self.panel == Panel::Progress {
                "关闭"
            } else {
                "取消"
            };
            bar.child(
                row()
                    .flex_none()
                    .child(
                        action_button("cancel", label, None, Tone::Neutral, c, cx, |v, _, _| {
                            v.close()
                        })
                        .unavailable(self.testing || self.busy),
                    )
                    .when(!browser, |s| s.child(footer)),
            )
        };
        modal = modal.child(bar);
        if inline {
            return div().flex_1().min_w_0().h_full().child(modal);
        }
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x00000055))
            .flex()
            .justify_center()
            .items_center()
            .child(modal)
    }
}
