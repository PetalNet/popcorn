use super::*;
impl Desktop {
    pub(super) fn home(&self, p: Palette, cx: &Cx) -> Div {
        let d = self.s.node();
        let mut top = hero(p)
            .bg(self.motion.tint(Area::Sharing, p.tonal, p))
            .child(
                row()
                    .child(hardware_tile(&d.targets_summary, p))
                    .child(label(d.targets_summary.clone(), p)),
            );
        if let Some(r) = &d.running {
            top = top
                .child(
                    row()
                        .child(tag("Serving now", p.green, p.good))
                        .child(title(self.s.model_name(&r.model)).text_size(px(22.)))
                        .child(space())
                        .child(
                            tag(
                                format!("/e/{}/v1", friendly(&r.binding_id, "…")),
                                p.on_key,
                                p.selected,
                            )
                            .font_family(MONO),
                        ),
                )
                .child(label(
                    format!(
                        "{}   ·   {}   ·   {}",
                        friendly(&r.requester, "Collective member"),
                        friendly(&r.collective, "Collective"),
                        friendly(&r.harness, "AI tool")
                    ),
                    p,
                ))
                .child(
                    row().children(
                        ["Speed", "Tokens sent", "Elapsed", "Waiting"]
                            .iter()
                            .zip(&r.metrics)
                            .map(|(l, n)| metric(l, n.clone(), p)),
                    ),
                );
        }
        let pause = button("pause", "Pause 2h", cx, |v, _| {
            v.send(Command::Control(TrayCommand::Pause))
        })
        .bg(p.key);
        top = match d.sharing() {
            Sharing::Serving => top.child(
                row().child(pause).child(
                    button("stop", "Stop Now", cx, |v, _| {
                        v.send(Command::Control(TrayCommand::Stop))
                    })
                    .bg(p.stop)
                    .text_color(rgb(0xffffff)),
                ),
            ),
            Sharing::Ready if self.s.data.installed.is_empty() => top
                .child(title("No models installed"))
                .child(
                    row().child(primary("hero-browse", "Browse Models", p, cx, |v, _| {
                        v.s.navigate(Page::Models)
                    })),
                ),
            Sharing::Ready => top
                .child(title("Ready to share").text_color(p.green))
                .child("Your work comes first.")
                .child(row().child(pause)),
            Sharing::Standby => top
                .child(title(format!("Standing by · {}", d.profile)).text_color(p.on_key))
                .child(match d.standby_reason.as_str() {
                    "gaming" => "Paused for full-screen apps.",
                    "battery" => "On battery. Plug in to share.",
                    _ => "Waiting for an idle moment.",
                })
                .child(
                    row()
                        .when(
                            d.profile != "Dedicated"
                                && !matches!(d.standby_reason.as_str(), "gaming" | "battery"),
                            |r| {
                                r.child(primary(
                                    "dedicate",
                                    "Switch to Dedicated",
                                    p,
                                    cx,
                                    |v, _| v.send(Command::SetProfile("Dedicated".into())),
                                ))
                            },
                        )
                        .child(pause),
                ),
            Sharing::Quiet => top
                .child(
                    title(format!("Quiet Hours active ({})", d.quiet_schedule)).text_color(p.amber),
                )
                .child("Sharing resumes after Quiet Hours.")
                .child(row().child(
                    button("edit-quiet", "Edit Quiet Hours", cx, |v, _| v.settings()).bg(p.key),
                )),
            Sharing::Paused => top
                .child(title("Sharing is paused").text_color(p.amber))
                .child(
                    d.manual_pause_until_unix
                        .and_then(|stamp| chrono::DateTime::from_timestamp(stamp, 0))
                        .map_or("Resume when you’re ready.".into(), |t| {
                            format!(
                                "Your pause ends {}.",
                                t.with_timezone(&chrono::Local).format("%a at %H:%M")
                            )
                        }),
                )
                .child(
                    row().child(primary("resume", "Resume Sharing", p, cx, |v, _| {
                        v.send(Command::Control(TrayCommand::Resume))
                    })),
                ),
            Sharing::ManualOff => top
                .child(title("Manual sharing is off"))
                .child("Start sharing when ready.")
                .child(
                    row().child(primary("start", "Start Sharing", p, cx, |v, _| {
                        v.send(Command::Control(TrayCommand::Resume))
                    })),
                ),
        };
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
                                ["Weights", "Cache", "Free", "Reserve"]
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
                top = top.child(label("Memory details unavailable", p));
            }
        }
        let mut groups = self.motion.card(Area::Collective, p).gap_0();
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
                    .child(button(("invite", i), "Invite", cx, move |v, _| v.invite(i)).bg(p.key)),
            );
            for peer in &g.peers {
                let models_text = if peer.model_count == 1 {
                    "1 model".into()
                } else {
                    format!("{} models", peer.model_count)
                };
                groups = groups.child(
                    row()
                        .flex_wrap()
                        .py(px(8.))
                        .pl(px(12.))
                        .border_t_1()
                        .border_color(p.line)
                        .child(hardware_glyph(&peer.target_label, px(16.), p.muted))
                        .child(peer.node_alias.clone())
                        .child(label(format!("· {}", peer.target_label), p))
                        .child(space())
                        .child(label(models_text, p))
                        .child(match peer.state.as_str() {
                            "Ready" => tag("Ready", p.green, p.good),
                            "Busy" | "Quiet" => tag(peer.state.clone(), p.amber, p.warn),
                            _ => tag(peer.state.clone(), p.muted, p.key),
                        }),
                );
            }
            for fp in g
                .pending_redemptions
                .iter()
                .filter(|fp| !fp.starts_with("phone-"))
            {
                let approve = Command::Confirm(g.id.clone(), fp.clone(), true);
                let deny = Command::Confirm(g.id.clone(), fp.clone(), false);
                groups = groups.child(
                    row()
                        .flex_wrap()
                        .py(px(10.))
                        .border_t_1()
                        .border_color(p.line)
                        .child(
                            col()
                                .gap(px(3.))
                                .min_w_0()
                                .flex_1()
                                .child("Wants to join")
                                .child(mono(confirmation_code(fp)).text_color(p.muted)),
                        )
                        .child(
                            button(format!("deny-{i}-{fp}"), "Deny", cx, move |v, _| {
                                v.send(deny.clone())
                            })
                            .bg(p.danger)
                            .text_color(p.red),
                        )
                        .child(primary(
                            format!("approve-{i}-{fp}"),
                            "Approve",
                            p,
                            cx,
                            move |v, _| v.send(approve.clone()),
                        )),
                );
            }
        }
        if self.s.data.collectives.is_empty() {
            groups = groups.child(label("Create or join a private group.", p));
        }

        let controls = self
            .motion
            .card(Area::Sharing, p)
            .child(
                row()
                    .child("Computer Name")
                    .when(!self.s.renaming, |r| {
                        r.child(space()).child(d.name.clone()).child(
                            button("rename", "Rename", cx, |v, _| {
                                v.fill_alias = Some(v.s.node().name.clone());
                                v.focus_name = true;
                                v.s.renaming = true;
                            })
                            .bg(p.subcard),
                        )
                    })
                    .when(self.s.renaming, |r| {
                        r.child(div().flex_1().child(Input::new(&self.alias)))
                            .child(primary("save-name", "Save", p, cx, |v, cx| {
                                if v.save_name(cx) {
                                    v.s.renaming = false;
                                }
                            }))
                            .child(
                                button("cancel-name", "Cancel", cx, |v, _| v.s.renaming = false)
                                    .bg(p.subcard),
                            )
                    }),
            )
            .child(separator(p))
            .child("Sharing Mode")
            .child(self.profiles(p, cx))
            .child(separator(p))
            .child(self.quiet(p, cx))
            .child(separator(p))
            .child(
                row()
                    .child("Priority")
                    .child(space())
                    .child(label("Your work comes first", p)),
            )
            .child(separator(p))
            .child(row().child("Content Filter").child(space()).child(tag(
                match d.filtered {
                    Some(true) => "Enabled",
                    Some(false) => "Off",
                    None => "Unavailable",
                },
                p.muted,
                p.key,
            )));
        let empty = self.s.data.collectives.is_empty();
        let step = self.s.onboarding_step;
        col()
            .when(!self.s.data.onboarding_completed, |c| {
                c.child(
                    hero(p).bg(p.tonal).child(
                        row()
                            .flex_wrap()
                            .child(
                                col()
                                    .gap_1()
                                    .child(title("Finish setting up Popcorn"))
                                    .child(label(
                                        format!(
                                            "Paused on Step {} of {} ({})",
                                            step + 1,
                                            SETUP_STEPS.len(),
                                            SETUP_STEPS[step]
                                        ),
                                        p,
                                    )),
                            )
                            .child(space())
                            .child(
                                button("mark-done", "Mark done", cx, |v, _| {
                                    v.complete_setup(false)
                                })
                                .bg(p.key),
                            )
                            .child(primary("resume", "Resume setup", p, cx, move |v, _| {
                                v.setup(step)
                            })),
                    ),
                )
            })
            .when(
                self.s.data.onboarding_completed
                    && !self.prefs.banner_dismissed
                    && (empty || self.s.data.installed.is_empty()),
                |c| {
                    c.child(
                        panel(p)
                            .py(px(12.))
                            .child(
                                row()
                                    .child(title("Getting started").text_size(px(16.)))
                                    .child(space())
                                    .child(
                                        button("dismiss-strip", "Dismiss", cx, |v, _| {
                                            v.prefs.banner_dismissed = true;
                                            v.save_prefs("")
                                        })
                                        .text_color(p.muted),
                                    ),
                            )
                            .child(
                                row()
                                    .gap(px(6.))
                                    .flex_wrap()
                                    .when(empty, |r| {
                                        r.child(
                                            button(
                                                "create-banner",
                                                "Create Collective",
                                                cx,
                                                |v, _| v.s.sheet = Sheet::CreateCollective,
                                            )
                                            .bg(p.subcard),
                                        )
                                    })
                                    .when(self.s.data.installed.is_empty(), |r| {
                                        r.child(
                                            button("browse", "Browse Models", cx, |v, _| {
                                                v.s.navigate(Page::Models)
                                            })
                                            .bg(p.subcard),
                                        )
                                    }),
                            ),
                    )
                },
            )
            .child(top)
            .child(
                row()
                    .flex_wrap()
                    .child(title("My Collectives"))
                    .child(space())
                    .child(primary("new-group", "+ New Collective", p, cx, |v, _| {
                        v.s.sheet = Sheet::CreateCollective
                    }))
                    .child(
                        button("join-group", "Join with Invite", cx, |v, _| {
                            v.s.sheet = Sheet::JoinCollective
                        })
                        .bg(p.key),
                    ),
            )
            .child(groups)
            .child(title("Quick Controls"))
            .child(controls)
    }
}

fn confirmation_code(fp: &str) -> String {
    let code = fp
        .rsplit_once(':')
        .map_or(fp, |(_, raw)| raw)
        .chars()
        .filter(char::is_ascii_hexdigit)
        .take(8)
        .collect::<String>()
        .to_ascii_uppercase();
    if code.len() == 8 {
        format!("{} · {}", &code[..4], &code[4..])
    } else {
        fp.chars().take(8).collect()
    }
}
