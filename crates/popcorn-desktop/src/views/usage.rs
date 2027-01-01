use super::*;
impl Desktop {
    pub(super) fn usage(&self, p: Palette) -> Div {
        let u = &self.s.data.usage;
        let hours = |i: usize| u.confirmed.map_or("—".into(), |n| format!("{:.1} h", n[i]));
        let count = |n: Option<u32>| n.map_or("—".into(), |n| n.to_string());
        let top = hero(p)
            .child(title("Confirmed Reciprocity"))
            .child(label("Paired Usage Receipts · GPU-hours", p))
            .child(
                row()
                    .child(metric("Contributed", hours(0), p))
                    .child(metric("Consumed", hours(1), p))
                    .child(metric("Pending", count(u.pending), p))
                    .child(metric("Disputed", count(u.disputed), p)),
            );
        let mut heat = panel(p).gap(px(4.));
        let days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        if let Some(grid) = u.hours {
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
                    .justify_between()
                    .children(["00", "04", "08", "12", "16", "20", "23"].map(mono)),
            );
            for (day, values) in days.into_iter().zip(grid) {
                heat = heat.child(
                    row()
                        .gap(px(4.))
                        .child(label(day, p).w(px(40.)))
                        .children(values.map(|v| cell(v).flex_1())),
                );
            }
            heat = heat.child(
                row().mt(px(12.)).children(
                    ["Idle", "Low", "Med", "High", "Quiet Hours", "Unknown"]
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
            heat = heat.child(label("Hourly coverage unavailable", p));
        }
        let mut bars = panel(p);
        if let Some(values) = u.days {
            let max = values.iter().flatten().copied().fold(1., f32::max);
            bars = bars
                .child(
                    row().items_end().justify_between().children(
                        (0..7)
                            .map(|i| {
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
                                                .child(mono(format!("{h:.1}")))
                                                .child(
                                                    div()
                                                        .w(px(22.))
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
                    [("Contributed", p.contributed), ("Consumed", p.consumed)].map(|(t, color)| {
                        row()
                            .gap(px(6.))
                            .child(div().size(px(10.)).rounded(px(2.)).bg(color))
                            .child(label(t, p))
                    }),
                ));
        } else {
            bars = bars.child(label("Daily coverage unavailable", p));
        }
        col()
            .child(top)
            .child(title(if self.s.live {
                "Availability Forecast by Day & Hour"
            } else {
                "Served Compute by Day & Hour"
            }))
            .child(heat)
            .child(title("Contributed vs. Consumed (GPU-hours)"))
            .child(bars)
            .child(title("Recent Inference Runs"))
            .child(
                panel(p)
                    .when(u.recent.is_empty(), |b| b.child(label("No recent runs", p)))
                    .children(u.recent.iter().cloned().map(mono)),
            )
    }
}
