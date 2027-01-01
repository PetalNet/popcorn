use super::*;
use chrono::Datelike;
fn duration(hours: f32) -> String {
    if hours <= 0. {
        "0 min".into()
    } else if hours < 1. / 60. {
        "< 1 min".into()
    } else if hours < 1. {
        format!("{:.0} min", (hours * 60.).min(59.))
    } else {
        format!("{hours:.1} h")
    }
}
fn relative_time(stamp: i64) -> String {
    let age = chrono::Utc::now().timestamp().saturating_sub(stamp);
    match age {
        ..60 => "Just now".into(),
        60..3600 => format!("{} min ago", age / 60),
        3600..86400 => format!("{} h ago", age / 3600),
        _ => format!("{} d ago", age / 86400),
    }
}
impl Desktop {
    pub(super) fn usage(&self, p: Palette, cx: &Cx) -> Div {
        let u = &self.s.data.usage;
        let hours = |i: usize| u.confirmed.map_or("—".into(), |n| duration(n[i]));
        let count = |n: Option<u32>| n.map_or("—".into(), |n| n.to_string());
        let has_forecast = u.has_forecast();
        let has_daily = u.has_daily();
        let empty = !has_daily
            && u.recent_runs.is_empty()
            && u.recent.is_empty()
            && u.confirmed.unwrap_or_default() == [0., 0.]
            && u.pending.unwrap_or_default() == 0
            && u.disputed.unwrap_or_default() == 0;
        let hint = "No shared activity yet.";
        let top = hero(p)
            .child(title("Sharing Balance"))
            .child(label("Last 7 days · Prompts stay private.", p))
            .when(empty, |c| c.child(hint))
            .when(!empty, |c| {
                c.child(
                    row()
                        .child(metric("Shared", hours(0), p))
                        .child(metric("Used", hours(1), p))
                        .when(u.pending.unwrap_or_default() > 0, |r| {
                            r.child(metric("Pending", count(u.pending), p))
                        })
                        .when(u.disputed.unwrap_or_default() > 0, |r| {
                            r.child(metric("Disputed", count(u.disputed), p))
                        }),
                )
            });
        if empty && !has_forecast {
            return col().child(
                top.child(
                    row()
                        .child(primary("usage-models", "Browse Models", p, cx, |v, _| {
                            v.s.navigate(Page::Models)
                        }))
                        .child(
                            button("usage-connect", "Connect", cx, |v, _| {
                                v.s.navigate(Page::Endpoints)
                            })
                            .bg(p.subcard),
                        ),
                ),
            );
        }
        let mut heat = panel(p).gap(px(4.));
        let days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        if let Some(grid) = u.hours.filter(|_| has_forecast) {
            let colors = [p.idle, p.low, p.mid, p.high, p.quiet, p.canvas];
            let cell = move |v: u8| {
                div()
                    .h(px(16.))
                    .rounded(px(4.))
                    .bg(colors[v.min(5) as usize])
                    .when(v == 5, |b| b.border_1().border_color(p.line))
                    .when(v == 4, |b| b.border_1().border_color(p.edge))
            };
            heat = heat.child(
                row()
                    .pl(px(44.))
                    .gap(px(4.))
                    .children(["12am", "6am", "12pm", "6pm"].map(|s| mono(s).flex_1())),
            );
            for (i, (day, values)) in days.into_iter().zip(grid).enumerate() {
                heat = heat.child(
                    row()
                        .gap(px(4.))
                        .child(label(day, p).w(px(40.)).when(
                            i == chrono::Local::now().weekday().num_days_from_monday() as usize,
                            |b| b.font_weight(FontWeight::BOLD).text_color(p.ink),
                        ))
                        .children(values.map(|v| cell(v).flex_1())),
                );
            }
            heat = heat.child(
                row().flex_wrap().mt(px(12.)).children(
                    [
                        "Unavailable",
                        "Low",
                        "Med",
                        "High",
                        "Quiet Hours",
                        "Unknown",
                    ]
                    .iter()
                    .enumerate()
                    .map(|(i, t)| {
                        row()
                            .gap(px(4.))
                            .child(cell(i as u8).w(px(16.)))
                            .child(label(*t, p))
                    }),
                ),
            );
        } else {
            heat = heat.child(label("More activity needed for forecasts.", p));
        }
        let mut bars = panel(p);
        if let Some(values) = u.days.filter(|_| has_daily) {
            let max = values
                .iter()
                .flatten()
                .copied()
                .fold(f32::EPSILON, f32::max);
            bars =
                bars.child(
                    row().gap(px(4.)).items_end().justify_between().children(
                        (0..7)
                            .map(|i| {
                                if i == 6 {
                                    return "Today".into();
                                }
                                (chrono::Local::now() - chrono::Duration::days(6 - i))
                                    .format("%a")
                                    .to_string()
                            })
                            .zip(values)
                            .map(|(day, vs)| {
                                col()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(row().items_end().gap(px(5.)).children(
                                        vs.into_iter().enumerate().map(|(i, h)| {
                                            col()
                                                .gap(px(4.))
                                                .items_center()
                                                .when(h > 0., |c| {
                                                    c.child(
                                                        mono(if h < 0.05 {
                                                            "<.1".into()
                                                        } else {
                                                            format!("{h:.1}")
                                                        })
                                                        .text_size(px(10.)),
                                                    )
                                                })
                                                .child(
                                                    div()
                                                        .w(px(18.))
                                                        .when(h > 0., |d| d.min_h(px(4.)))
                                                        .h(px(100. * h / max))
                                                        .rounded_t(px(4.))
                                                        .bg([p.contributed, p.consumed][i]),
                                                )
                                        }),
                                    ))
                                    .child(label(day, p))
                            }),
                    ),
                )
                .child(row().children(
                    [("Shared", p.contributed), ("Used", p.consumed)].map(|(t, color)| {
                        row()
                            .gap(px(6.))
                            .child(div().size(px(10.)).rounded(px(2.)).bg(color))
                            .child(label(t, p))
                    }),
                ));
        } else {
            bars = bars.child(label("No daily totals yet.", p));
        }
        col()
            .child(top)
            .child(title("Expected Availability"))
            .child(heat)
            .child(title("Last 7 Days"))
            .child(bars)
            .child(title("Recent Activity"))
            .child(
                panel(p)
                    .when(u.recent_runs.is_empty() && u.recent.is_empty(), |b| {
                        b.child(label("No recent activity.", p))
                    })
                    .children(u.recent_runs.iter().map(|run| {
                        let shared = matches!(
                            run.role.to_ascii_lowercase().as_str(),
                            "provider" | "shared" | "contributed"
                        );
                        let peer = if shared {
                            &run.consumer_alias
                        } else {
                            &run.provider_alias
                        };
                        row()
                            .flex_wrap()
                            .child(if shared {
                                tag("Shared", p.green, p.good)
                            } else {
                                tag("Used", p.on_key, p.selected)
                            })
                            .child(self.s.model_name(&run.model_id))
                            .child(label(
                                friendly(peer.as_deref().unwrap_or_default(), "Peer"),
                                p,
                            ))
                            .child(space())
                            .child(label(relative_time(run.ended_at_unix), p))
                            .child(mono(duration(run.compute_seconds / 3600.)))
                    }))
                    .children(
                        u.recent
                            .iter()
                            .filter(|_| u.recent_runs.is_empty())
                            .enumerate()
                            .map(|(i, run)| {
                                let (model, time) = run.rsplit_once(" · ").unwrap_or((run, ""));
                                row()
                                    .when(i > 0, |r| {
                                        r.pt(px(10.)).border_t_1().border_color(p.line)
                                    })
                                    .child(friendly(model, "Model run"))
                                    .child(space())
                                    .child(
                                        mono(friendly(time, ""))
                                            .bg(p.code)
                                            .px(px(8.))
                                            .rounded(px(6.)),
                                    )
                            }),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::duration;
    #[test]
    fn short_durations() {
        assert_eq!(duration(0.), "0 min");
        assert_eq!(duration(12. / 3600.), "< 1 min");
        assert_eq!(duration(14. / 60.), "14 min");
        assert_eq!(duration(2.4), "2.4 h");
    }
}
