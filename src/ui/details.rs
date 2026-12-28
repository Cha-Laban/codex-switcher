use super::*;
use crate::{profile::Profile, progress::STEPS};

pub(crate) fn duration(seconds: i64) -> String {
    if seconds <= 0 {
        return "已到期".into();
    }
    let minutes = seconds / 60;
    if minutes == 0 {
        return "不足 1 分钟".into();
    }
    let mut parts = vec![];
    if minutes >= 1440 {
        parts.push(format!("{}天", minutes / 1440))
    }
    if minutes % 1440 >= 60 {
        parts.push(format!("{}小时", minutes % 1440 / 60))
    }
    if minutes % 60 != 0 {
        parts.push(format!("{}分", minutes % 60))
    }
    parts.join(" ")
}
fn date(t: Option<i64>) -> String {
    let Some(end) = t.and_then(|v| chrono::DateTime::from_timestamp(v, 0)) else {
        return "未提供".into();
    };
    let left = end.timestamp() - now();
    let text = if left > 0 {
        format!("剩余 {}", duration(left))
    } else {
        "已到期".into()
    };
    format!(
        "{text}  ·  {}",
        end.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M")
    )
}
pub(super) fn subscription(a: &Account, u: &Usage, p: &Profile) -> String {
    if u.expired {
        return "订阅状态待重新登录后确认".into();
    }
    if plan(a, Some(u)).eq_ignore_ascii_case("free") {
        return "免费套餐".into();
    }
    let t = u.until.or(p.subscription);
    if u.subscription_error && t.is_none() {
        return "订阅有效期查询失败".into();
    }
    let stale = if u.subscription_error && t.is_some() {
        "（查询失败，显示上次记录）"
    } else {
        ""
    };
    format!("订阅有效期  {}{stale}", date(t))
}
fn meter(value: f64, shade: u32, c: Colors) -> Div {
    div()
        .w_full()
        .h(px(5.))
        .rounded_full()
        .bg(rgb(c.button))
        .child(
            div()
                .h_full()
                .w(relative((value.clamp(0., 100.) / 100.) as f32))
                .rounded_full()
                .bg(linear_gradient(
                    90.,
                    linear_color_stop(rgb(shade), 0.),
                    linear_color_stop(
                        rgb(match shade {
                            0x13b866 => 0x22d391,
                            0xf28a19 => 0xffb11a,
                            0x315cff => 0x13b5c2,
                            _ => shade,
                        }),
                        1.,
                    ),
                )),
        )
}
pub(super) fn quotas(u: &Usage, c: Colors, compact: bool) -> Div {
    let mut lines = column().gap_3();
    if u.windows.is_empty() {
        return lines.child(muted("5h 额度  --                         周额度  --", c));
    }
    for chunk in u.windows.chunks(2) {
        let mut bars = row().gap_4().items_start();
        for (name, n, t) in chunk {
            let sep = if compact { "\n" } else { "  " };
            let text = match t {
                Some(t) if *t > now() => {
                    format!("{} 后重置{sep}({})", duration(*t - now()), clock(*t))
                }
                Some(t) => format!("待刷新{sep}({})", clock(*t)),
                None => "重置时间未提供".to_string(),
            };
            let shade = color(*n);
            bars = bars.child(
                column()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        row().justify_between().child(name.clone()).child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(shade))
                                .child(format!("{n:.0}%")),
                        ),
                    )
                    .child(meter(*n, shade, c))
                    .child(muted(text, c)),
            );
        }
        lines = lines.child(bars);
    }
    lines
}
impl Main {
    pub(super) fn detail_ui(&self, c: Colors, cx: &mut Ctx) -> (Div, Div) {
        let id = &self.note_id;
        let Some(a) = self.state.records.get(id) else {
            return (column().child("账号已移除"), row());
        };
        let u = self.state.usage.get(id).cloned().unwrap_or_default();
        let p = a.profile();
        let active = self.state.active.as_ref() == Some(id);
        let header = row()
            .child(Icon::new(I::CircleUser))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(a.email.clone()),
            )
            .child(muted(
                if u.expired {
                    "认证失效".into()
                } else {
                    plan(a, Some(&u)).to_uppercase()
                },
                c,
            ))
            .child(muted(if active { "当前使用" } else { "" }, c).text_color(rgb(c.accent)));
        let mut body = column().gap_3().child(header);
        let pair = |title: &'static str, value: String| {
            row()
                .child(muted(title, c).w(px(114.)))
                .child(div().flex_1().child(value))
        };
        body = body
            .child(pair("登录方式", p.provider.clone()))
            .child(pair("用户 ID", p.user.clone()))
            .child(pair("账号 ID", a.account_id.clone()))
            .child(pair(
                "备注",
                if a.note.is_empty() {
                    "--".into()
                } else {
                    a.note.clone()
                },
            ))
            .child(
                row()
                    .bg(rgb(c.base))
                    .p_3()
                    .rounded_lg()
                    .justify_between()
                    .child(subscription(a, &u, &p))
                    .child(
                        job(
                            "renew-sub".into(),
                            "刷新订阅",
                            cx,
                            Action::Subscription(id.clone()),
                        )
                        .ghost()
                        .unavailable(self.busy),
                    ),
            )
            .child(pair("访问令牌有效期", date(p.access)))
            .child(pair("身份令牌有效期", date(p.identity)))
            .child(muted("令牌可以自动续期，身份令牌过期不代表订阅失效。", c))
            .child(quotas(&u, c, self.compact))
            .child(pair(
                "额度更新",
                if u.time > 0 {
                    clock(u.time)
                } else {
                    "尚未刷新".into()
                },
            ))
            .child(pair(
                "本机切换时间",
                self.state
                    .switched
                    .get(id)
                    .map(|t| clock(*t))
                    .unwrap_or("暂无记录".into()),
            ));
        if let Some(ms) = self.state.switch_timings.get(id) {
            body = body.child(pair("上次切换耗时", format!(
                "{:.2} 秒 · 准备 {:.2} 秒 · 退出 {:.2} 秒 · 启动 {:.2} 秒",
                ms.iter().sum::<u64>() as f64 / 1000.,
                ms[..3].iter().sum::<u64>() as f64 / 1000.,
                ms[3] as f64 / 1000., ms[6] as f64 / 1000.
            )));
        }
        if !u.error.is_empty() {
            body = body.child(muted(u.error, c).text_color(rgb(0xde5544)));
        }
        if !self.feedback.is_empty() {
            body = body.child(muted(self.feedback.clone(), c));
        }
        let id = id.clone();
        let refreshing = self.refreshing_id(&id);
        let tools = row()
            .flex_none()
            .child(
                action_button(
                    "detail-close",
                    "关闭",
                    Some(Icon::new(I::Close)),
                    Tone::Neutral,
                    c,
                    cx,
                    |v, _, _| v.close(),
                )
                .unavailable(self.busy),
            )
            .child(
                action_button(
                    "refresh-one",
                    if refreshing {
                        "刷新中…"
                    } else {
                        "刷新额度"
                    },
                    Some(Icon::default().path("switcher/refresh.svg")),
                    Tone::Soft,
                    c,
                    cx,
                    move |v, _, cx| v.run(Action::Refresh(Some(id.clone())), cx),
                )
                .unavailable(self.busy || refreshing),
            )
            .child(
                action_button(
                    "note",
                    "备注",
                    Some(Icon::new(I::File)),
                    Tone::Neutral,
                    c,
                    cx,
                    |v, w, cx| v.open(Panel::Note, w, cx),
                )
                .unavailable(self.busy),
            )
            .child(
                action_button(
                    "export-one",
                    "导出",
                    Some(Icon::new(I::ArrowUp)),
                    Tone::Neutral,
                    c,
                    cx,
                    |v, w, cx| {
                        v.selected = BTreeSet::from([v.note_id.clone()]);
                        v.open(Panel::Export, w, cx)
                    },
                )
                .unavailable(self.busy),
            );
        let mut login = row().flex_none().child(
            action_button(
                "login-again",
                "重新授权",
                None,
                Tone::Soft,
                c,
                cx,
                |v, _, cx| {
                    v.close();
                    v.run(Action::Login, cx)
                },
            )
            .unavailable(self.busy),
        );
        if !active && !a.trashed && !u.expired {
            login = login.child(
                action_button(
                    "go",
                    "切换并启动",
                    Some(Icon::default().path("switcher/switch.svg")),
                    Tone::Primary,
                    c,
                    cx,
                    |v, _, cx| {
                        v.close();
                        v.run(Action::Switch(v.note_id.clone()), cx)
                    },
                )
                .unavailable(self.busy),
            );
        }
        let footer = row()
            .w_full()
            .flex_wrap()
            .justify_end()
            .child(tools)
            .child(login);
        (body, footer)
    }
    pub(super) fn progress_ui(&self, c: Colors, cx: &mut Ctx) -> (Div, Div) {
        let mut body = column().gap_3();
        let mut footer = row();
        if self.queued.is_some() {
            return (
                body.child("当前请求结束后优先切换，无需等全部账号刷新。"),
                footer.child(btn("stop-wait", "取消排队", cx, |v, _, _| {
                    v.queued = None;
                    v.message = "已取消排队".into();
                    v.notice_until = now() + 3;
                    v.close()
                })),
            );
        }
        let cancelled = self.progress.as_ref().is_some_and(|p| p.cancelled());
        let index = if self.busy || self.failed {
            self.last_step.min(STEPS.len() - 1)
        } else {
            STEPS.len()
        };
        // Keep the original step indices for cancellation, recovery and saved timings.
        let groups = [
            (0..3, "检查账号与凭据"),
            (3..4, STEPS[3].0),
            (4..6, "备份并切换账号"),
            (6..7, STEPS[6].0),
            (7..8, STEPS[7].0),
        ];
        let pct = if cancelled {
            0
        } else {
            groups.iter().filter(|(range, _)| range.end <= index).count() * 100 / groups.len()
        };
        let target = self
            .state
            .records
            .get(&self.note_id)
            .map(|a| a.email.clone())
            .unwrap_or("恢复原登录".into());
        let shade = if self.failed {
            0xdf5949
        } else if self.busy {
            0x315cff
        } else {
            c.accent
        };
        body = body
            .child(
                row()
                    .justify_between()
                    .child(target)
                    .child(format!("{pct}%")),
            )
            .child(meter(pct as f64, shade, c));
        if !cancelled {
            for (range, title) in groups {
                let (status, icon, tone) = if range.end <= index {
                    ("已完成", I::CircleCheck, c.accent)
                } else if range.start > index {
                    ("等待", I::Dash, c.sub)
                } else if self.failed {
                    ("失败", I::CircleX, shade)
                } else {
                    ("处理中", I::LoaderCircle, shade)
                };
                let mut step = row()
                    .gap_3()
                    .child(Icon::new(icon).small().text_color(rgb(tone)))
                    .child(title)
                    .child(div().flex_1())
                    .child(muted(status, c).text_color(rgb(tone)));
                if range.contains(&index) && self.busy {
                    step = step.child(muted(STEPS[index].1, c));
                } else if !self.busy && !self.failed {
                    if let Some(ms) = self.state.switch_timings.get(&self.note_id) {
                        let elapsed = ms[range].iter().sum::<u64>();
                        step = step.child(muted(format!("{:.2} 秒", elapsed as f64 / 1000.), c));
                    }
                }
                body = body.child(step.py(px(2.)));
            }
        }
        body = body.child(div().p_3().rounded_lg().bg(rgb(c.base)).child(
            if cancelled && self.busy {
                "正在等待当前请求结束，已取消后续操作".into()
            } else if self.failed && !cancelled {
                format!("{}失败 · {}", STEPS[index].0, self.message)
            } else {
                self.message.clone()
            },
        ));
        if self.busy && index < 3 && !cancelled {
            footer = footer.child(btn("cancel-switch", "取消切换", cx, |v, _, _| {
                if let Some(p) = &v.progress {
                    p.cancel()
                }
            }));
        }
        if !self.busy && self.failed && !cancelled && self.state.rollback.is_some() && index >= 5 {
            footer = footer.child(btn("undo-switch", "恢复登录", cx, |v, _, cx| {
                v.close();
                v.run(Action::Restore, cx)
            }));
        }
        (body, footer)
    }
}
