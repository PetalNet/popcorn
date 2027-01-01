use super::*;
impl Desktop {
    pub(super) fn home(&self, p: Palette, cx: &Cx) -> Div {
        let d = self.s.node();
        let mut top = hero(p).child(
            row()
                .child(title("Live Running Inference"))
                .child(space())
                .child(if d.paused {
                    tag("Paused", p.amber, p.warn)
                } else if d.running.is_some() {
                    tag("Running now", p.green, p.good)
                } else {
                    tag("Idle", p.muted, p.key)
                }),
        );
        if let Some(r) = &d.running {
            top = top
                .child(
                    row()
                        .child(title(r.model.clone()).text_size(px(22.)))
                        .child(space())
                        .child(
                            tag(format!("/e/{}/v1", r.binding_id), p.on_key, p.selected)
                                .font_family(MONO),
                        ),
                )
                .child(label(
                    format!("{}   ·   {}   ·   {}", r.requester, r.collective, r.harness),
                    p,
                ))
                .child(
                    row().children(
                        ["Decode speed", "Tokens out", "Elapsed", "Wait slot"]
                            .iter()
                            .zip(&r.metrics)
                            .map(|(l, n)| metric(l, n.clone(), p)),
                    ),
                );
        } else {
            top = top.child(label(format!("{} has no active inference.", d.name), p));
        }
        let pause = if d.paused {
            button("resume", "Resume Auto", cx, |v, _| {
                v.send(Command::Control(TrayCommand::Resume))
            })
            .bg(p.fill)
            .text_color(rgb(0xffffff))
        } else {
            button("pause", "Pause 2h", cx, |v, _| {
                v.send(Command::Control(TrayCommand::Pause))
            })
            .bg(p.key)
        };
        top = top.child(
            row().child(pause).child(
                button("stop", "Stop Now", cx, |v, _| {
                    v.send(Command::Control(TrayCommand::Stop))
                })
                .bg(p.stop)
                .text_color(rgb(0xffffff))
                .when(d.running.is_none(), |b| b.opacity(0.45)),
            ),
        );
        if let Some(r) = &d.running {
            let total: f32 = r.vram.iter().sum();
            if total > 0. {
                let colors = [p.blue, p.green, p.key, p.amber];
                top = top
                    .child(
                        row()
                            .gap_0()
                            .h(px(10.))
                            .overflow_hidden()
                            .rounded_full()
                            .children(r.vram.iter().enumerate().map(|(i, v)| {
                                div()
                                    .bg(colors[i])
                                    .h_full()
                                    .w(relative(v / total))
                                    .when(i == 0, |b| b.rounded_l_full())
                                    .when(i == 3, |b| b.rounded_r_full())
                            })),
                    )
                    .child(
                        row().justify_between().children(
                            (if r.combined {
                                ["Used", "", "Free", "Reserve"]
                            } else {
                                ["Weights", "KV", "Free", "Reserve"]
                            })
                            .iter()
                            .enumerate()
                            .filter(|(_, l)| !l.is_empty())
                            .map(|(i, l)| {
                                row()
                                    .gap(px(5.))
                                    .child(div().size(px(8.)).rounded_full().bg(colors[i]))
                                    .child(mono(format!("{l} {:.1} GiB", r.vram[i])))
                            }),
                        ),
                    );
            } else {
                top = top.child(label("VRAM breakdown unavailable", p));
            }
        }
        let mut groups = panel(p).gap_0();
        for (i, g) in self.s.data.collectives.iter().enumerate() {
            groups = groups.child(
                row()
                    .min_h(px(60.))
                    .when(i > 0, |b| b.border_t_1().border_color(p.line))
                    .child(
                        col()
                            .gap_0()
                            .child(g.name.clone())
                            .child(label(g.summary.clone(), p)),
                    )
                    .child(space())
                    .child(
                        button(("invite", i), "Invite Ticket", cx, move |v, _| v.invite(i))
                            .bg(p.key),
                    ),
            );
        }
        if self.s.data.collectives.is_empty() {
            groups = groups.child(label("No Collectives yet", p));
        }
        let controls = panel(p).children(
            [
                ("Sharing Profile", d.profile.as_str()),
                ("Quiet Hours", d.quiet.as_str()),
                ("Own workloads preempt guests", "Always"),
                (
                    "Policy Filter",
                    match d.filtered {
                        Some(true) => "Enabled",
                        Some(false) => "Off",
                        None => "Unavailable",
                    },
                ),
            ]
            .into_iter()
            .map(|(key, value)| {
                row()
                    .child(key)
                    .child(space())
                    .child(tag(value.to_owned(), p.muted, p.key))
            }),
        );
        col()
            .child(top)
            .child(title("My Collectives"))
            .child(groups)
            .child(title("Quick Controls"))
            .child(controls)
    }
}
