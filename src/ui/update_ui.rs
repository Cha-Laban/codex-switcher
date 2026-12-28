use super::*;
use crate::updater::{self, State};

impl Main {
    pub(super) fn update_tick(&mut self, cx: &mut Ctx) {
        let rev = self.update.revision();
        if rev != self.update_revision {
            self.update_revision = rev;
            if matches!(
                self.update.snapshot(),
                State::Installed(_) | State::Failed(_)
            ) && self.update_last_check.is_none()
            {
                self.update_last_check = Some(Instant::now());
            }
            if let State::Available(v) = self.update.snapshot() {
                if self.panel != Panel::Settings {
                    self.message = format!("发现新版本 v{}，可在设置中升级", v.version);
                    self.notice_until = now() + 10;
                }
            }
            cx.notify();
        }
        // Optional local-only preference. Automatically check, but never install or restart
        // without a deliberate user click. Do not contact GitHub on every polling tick.
        if self.update_auto
            && !self.quitting
            && !self.working()
            && self
                .update_last_check
                .is_none_or(|t| t.elapsed().as_secs() >= 6 * 60 * 60)
            && matches!(
                self.update.snapshot(),
                State::Idle | State::Current | State::Failed(_) | State::Installed(_)
            )
        {
            self.update_last_check = Some(Instant::now());
            self.update.check();
        }
    }

    fn check_version(&mut self) {
        self.update_last_check = Some(Instant::now());
        self.update.check();
    }

    fn install_version(&mut self, cx: &mut Ctx) {
        if self.working() || self.quitting || !self.pending.is_empty() || self.cycle.is_some() {
            self.message = "请先等待当前账号操作完成，再安装更新".into();
            self.notice_until = now() + 8;
            cx.notify();
            return;
        }
        let State::Ready(p) = self.update.snapshot() else {
            return;
        };
        if crate::dialogs::confirm(&format!(
            "即将安装 Codex Switcher v{} 并重新启动。\n\n请先保存尚未保存的设置。账号库和 WebDAV 配置不会被覆盖。\n本预览版使用 GitHub HTTPS 与 SHA256 完整性校验，尚无独立发布者签名。确认安装？",
            p.version
        )).is_err() { return; }
        if self.update.install().is_ok() {
            // The helper waits for the single-instance lock before replacing files.
            self.quitting = true;
            cx.quit();
        }
        cx.notify();
    }

    pub(super) fn update_ui(&self, c: Colors, cx: &mut Ctx) -> Div {
        let state = self.update.snapshot();
        let mut box_ = column()
            .gap_2()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(rgb(c.line))
            .bg(rgb(c.card))
            .child(
                row()
                    .justify_between()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("软件更新"))
                    .child(muted(format!("当前版本 v{}", updater::CURRENT), c)),
            )
            .child(
                row()
                    .justify_between()
                    .child(muted("启动后自动检查新版本", c))
                    .child(
                        Switch::new("update-auto-check")
                            .checked(self.update_auto)
                            .on_click(cx.listener(|v, enabled: &bool, _, cx| {
                                match updater::save_auto_check(*enabled) {
                                    Ok(()) => {
                                        v.update_auto = *enabled;
                                        if *enabled {
                                            v.check_version();
                                        }
                                    }
                                    Err(e) => {
                                        v.feedback = e;
                                    }
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(muted(
                "检查和下载来自本项目 GitHub Releases；安装前需确认。",
                c,
            ));
        let check_button = |cx: &mut Ctx| {
            action_button(
                "update-check",
                "检查更新",
                None,
                Tone::Neutral,
                c,
                cx,
                |v, _, _| v.check_version(),
            )
        };
        let release_button = |cx: &mut Ctx| {
            btn("update-release", "查看发布页", cx, |v, _, _| {
                if open::that(updater::RELEASES).is_err() {
                    v.feedback = "无法打开发布页".into();
                }
            })
            .ghost()
        };
        match state {
            State::Idle => {
                box_ = box_.child(row().child(check_button(cx)).child(release_button(cx)));
            }
            State::Checking => {
                box_ = box_
                    .child(muted("正在连接 GitHub，检查更新…", c))
                    .child(check_button(cx).loading(true).unavailable(true));
            }
            State::Current => {
                box_ = box_
                    .child(div().text_color(rgb(c.accent)).child("当前已是最新版本"))
                    .child(row().child(check_button(cx)).child(release_button(cx)));
            }
            State::Available(v) => {
                box_ = box_
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(c.blue))
                            .child(format!(
                                "发现新版本 v{}{}",
                                v.version,
                                if v.preview { " · 预览版" } else { "" }
                            )),
                    )
                    .child(muted(
                        "适配当前系统与 CPU 架构；下载后会自动校验完整性。",
                        c,
                    ))
                    .when(!v.notes.is_empty(), |s| s.child(muted(v.notes, c)))
                    .child(
                        row()
                            .child(action_button(
                                "update-download",
                                "下载更新",
                                None,
                                Tone::Primary,
                                c,
                                cx,
                                |v, _, _| v.update.download(),
                            ))
                            .child(release_button(cx)),
                    );
            }
            State::Downloading { received, total } => {
                let percent = if total > 0 {
                    (received as f64 / total as f64).clamp(0., 1.)
                } else {
                    0.
                };
                box_ = box_
                    .child(
                        row()
                            .justify_between()
                            .child(muted(
                                format!(
                                    "正在下载 {:.1} / {:.1} MB",
                                    received as f64 / 1_048_576.,
                                    total as f64 / 1_048_576.
                                ),
                                c,
                            ))
                            .child(muted(format!("{:.0}%", percent * 100.), c)),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(8.))
                            .rounded_full()
                            .bg(rgb(c.line))
                            .child(
                                div()
                                    .w(relative(percent as f32))
                                    .h_full()
                                    .rounded_full()
                                    .bg(rgb(c.blue)),
                            ),
                    )
                    .child(
                        btn("update-cancel", "取消下载", cx, |v, _, _| {
                            v.update.cancel()
                        })
                        .ghost(),
                    );
            }
            State::Verifying => {
                box_ = box_
                    .child(muted("下载完成，正在验证 SHA256 并准备安装…", c))
                    .child(div().w_full().h(px(8.)).rounded_full().bg(rgb(c.accent)))
                    .child(
                        btn("update-cancel-verify", "取消", cx, |v, _, _| {
                            v.update.cancel()
                        })
                        .ghost(),
                    );
            }
            State::Ready(p) => {
                let busy = self.working()
                    || self.quitting
                    || !self.pending.is_empty()
                    || self.cycle.is_some();
                box_ = box_
                    .child(
                        div()
                            .text_color(rgb(c.accent))
                            .child(format!("v{} 已下载，校验通过", p.version)),
                    )
                    .child(muted(
                        if busy {
                            "当前账号任务仍在进行，请等待结束。"
                        } else {
                            "安装将退出并重新打开 Switcher，保留账号与配置。"
                        },
                        c,
                    ))
                    .child(
                        row()
                            .child(
                                action_button(
                                    "update-install",
                                    "安装并重启",
                                    None,
                                    Tone::Primary,
                                    c,
                                    cx,
                                    |v, _, cx| v.install_version(cx),
                                )
                                .unavailable(busy),
                            )
                            .child(
                                btn("update-discard", "取消更新", cx, |v, _, _| {
                                    v.update.cancel()
                                })
                                .ghost(),
                            ),
                    );
            }
            State::Failed(msg) => {
                box_ = box_
                    .child(
                        div()
                            .text_color(rgb(0xe05252))
                            .child(format!("更新失败：{msg}")),
                    )
                    .child(
                        row()
                            .child(action_button(
                                "update-retry",
                                "重试",
                                None,
                                Tone::Primary,
                                c,
                                cx,
                                |v, _, _| v.check_version(),
                            ))
                            .child(release_button(cx)),
                    );
            }
            State::Installed(msg) => {
                box_ = box_
                    .child(div().text_color(rgb(c.accent)).child(msg))
                    .child(row().child(check_button(cx)).child(release_button(cx)));
            }
            State::Installing => {
                box_ = box_.child(muted("正在退出并安装更新…", c));
            }
        }
        box_
    }
}
