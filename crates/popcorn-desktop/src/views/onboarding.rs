use super::*;

const ANDROID_URL: &str = "https://petalnet.github.io/popcorn/#android";

pub(super) const PROFILES: [(&str, &str); 3] = [
    ("Auto", "When idle"),
    ("Dedicated", "Always ready"),
    ("Manual", "Manual only"),
];

impl Desktop {
    pub(super) fn onboarding(&self, p: Palette, cx: &Cx) -> Div {
        let step = self.s.onboarding_step;
        let phone = step == SETUP_STEPS.len() - 1;
        let d = self.s.node();
        let bar = row()
            .child(self.brand(p, cx))
            .child(title("Set up Popcorn"))
            .child(tag(
                format!("Step {} of {}", step + 1, SETUP_STEPS.len()),
                p.muted,
                p.key,
            ))
            .child(space())
            .child(
                button("pause-setup", "Finish later", cx, |v, _| v.pause_setup())
                    .text_color(p.muted),
            );
        let offset = self.motion.step_offset().clamp(-1., 1.);
        let progress = row()
            .flex_shrink_0()
            .children(SETUP_STEPS.into_iter().enumerate().map(|(i, name)| {
                chip(("setup-step", i), name, i == step, p, cx, move |v, _| {
                    v.go_to_step(i)
                })
                .flex_1()
            }));
        let heading = |s: &'static str| title(s).text_size(px(22.));
        let area = match step {
            0 => Area::Name,
            1 => Area::Sharing,
            2 => Area::Collective,
            3 => Area::Models,
            _ => Area::Endpoint,
        };
        let card = col()
            .relative()
            .left(px(24. * offset))
            .opacity(1. - 0.5 * offset.abs())
            .p(px(22.))
            .gap(px(16.))
            .bg(self.motion.tint(area, p.surface, p))
            .rounded(px(20.))
            .border_1()
            .border_color(p.line);
        let card = match step {
            0 => card
                .child(heading("Welcome to Popcorn"))
                .child("Share spare computing power privately.")
                .children(
                    [
                        ("Your work comes first", "Sharing pauses when needed."),
                        ("Private by design", "Only invited members connect."),
                        (
                            "Works with your AI tools",
                            "Connect OpenCode, Claude Code or Codex.",
                        ),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(i, (name, desc))| {
                        row()
                            .child(if i == 0 {
                                hardware_tile(&d.targets_summary, p)
                            } else {
                                div()
                                    .size(px(34.))
                                    .rounded(px(10.))
                                    .bg(p.warm)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon(["", "network", "boxes"][i], p.tile_ink))
                            })
                            .child(
                                col()
                                    .gap_0()
                                    .child(title(name).text_size(px(15.)))
                                    .child(label(desc, p)),
                            )
                    }),
                )
                .child(separator(p))
                .child(
                    col()
                        .gap(px(6.))
                        .child("Name this computer")
                        .child(Input::new(&self.alias).h(px(42.)))
                        .child(label("Members see this name.", p)),
                ),
            1 => card
                .child(heading("Choose when to share"))
                .child(
                    row()
                        .bg(p.subcard)
                        .rounded(px(12.))
                        .p(px(12.))
                        .child(hardware_tile(&d.targets_summary, p))
                        .child(col().gap_0().child(d.targets_summary.clone()).child(label(
                            format!("{:.1} GB kept free for your system", d.reserve_gb),
                            p,
                        ))),
                )
                .child(self.profiles(p, cx))
                .child(self.quiet(p, cx))
                .child(label("Quiet Hours pause new jobs.", p)),
            2 => {
                let create = self.s.onboarding_collective_tab == 0;
                card.child(heading("Create or join a Collective"))
                    .child("A private group for sharing.")
                    .when_some(
                        self.clipboard_ticket
                            .as_ref()
                            .filter(|t| sheets::valid_ticket(t).is_some()),
                        |c, t| {
                            let token = t.clone();
                            c.child(row().child(label("Invite found on clipboard", p)).child(
                                primary("join-clipboard", "Join", p, cx, move |v, _| {
                                    if sheets::valid_ticket(&token).is_some() {
                                        v.send(Command::JoinCollective(token.clone()));
                                    }
                                }),
                            ))
                        },
                    )
                    .when(create, |c| {
                        c.child(
                            row().flex_wrap().children(
                                ["Family", "Friends", "Home Lab"]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, name)| {
                                        chip(("group-name", i), name, false, p, cx, move |v, _| {
                                            v.fill_group = Some(name.into())
                                        })
                                    }),
                            ),
                        )
                    })
                    .child(
                        row()
                            .child(chip("new-tab", "New Collective", create, p, cx, |v, _| {
                                v.s.onboarding_collective_tab = 0
                            }))
                            .child(chip(
                                "join-tab",
                                "Join with Invite",
                                !create,
                                p,
                                cx,
                                |v, _| v.s.onboarding_collective_tab = 1,
                            )),
                    )
                    .child(if create {
                        self.create_form(p, cx)
                    } else {
                        self.join_form(p, cx)
                    })
                    .children(self.s.data.collectives.iter().enumerate().map(|(i, g)| {
                        row()
                            .child(g.name.clone())
                            .child(tag("Connected", p.green, p.good))
                            .child(space())
                            .child(
                                button(
                                    ("invite", i),
                                    "Invite another computer",
                                    cx,
                                    move |v, _| v.invite(i),
                                )
                                .bg(p.key),
                            )
                    }))
                    .when(self.s.invite_loading || self.s.qr.is_some(), |c| {
                        c.child(self.ticket_card(p, cx))
                    })
            }
            3 => card
                .child(heading("Choose a starter model"))
                .child(
                    row()
                        .child(format!("Storage limit: {} GB ·", d.quota_gb))
                        .child(
                            button(
                                "storage-toggle",
                                if self.s.storage_open {
                                    "Done"
                                } else {
                                    "Change"
                                },
                                cx,
                                |v, _| v.s.storage_open = !v.s.storage_open,
                            )
                            .text_color(p.blue),
                        ),
                )
                .when(self.s.storage_open, |c| c.child(self.quota(p)))
                .child(self.target_picker(p, cx))
                .child(title("Starter Models"))
                .child(label("Downloads continue during setup.", p))
                .child(self.model_list(0, p, cx)),
            4 => card
                .child(heading("Connect your AI tools"))
                .when(!self.s.downloading.is_empty(), |c| {
                    c.child(tag("Downloading…", p.on_key, p.selected))
                })
                .child(self.tool_list(p))
                .child(self.connect(p, cx).rounded(px(12.)).bg(self.motion.tint(
                    Area::Tools,
                    p.surface,
                    p,
                )))
                .children(
                    self.s
                        .data
                        .bindings
                        .iter()
                        .filter(|b| b.is_chat())
                        .map(|b| {
                            row()
                                .flex_wrap()
                                .child(
                                    col()
                                        .flex_1()
                                        .min_w(px(140.))
                                        .gap_0()
                                        .child(self.s.model_name(&b.model_id))
                                        .child(label(b.node_alias.clone(), p)),
                                )
                                .child(self.chat_test(b, p, cx))
                        }),
                )
                .child(separator(p))
                .child(title("Your setup"))
                .children(
                    [
                        ("Computer", d.name.clone()),
                        ("Sharing Profile", d.profile.clone()),
                        ("Collectives", self.s.data.collectives.len().to_string()),
                        ("Installed models", self.s.data.installed.len().to_string()),
                    ]
                    .into_iter()
                    .map(|(key, value)| row().child(label(key, p)).child(space()).child(value)),
                ),
            _ => {
                // The install link is public. Request a pairing code only after explicit opt-in.
                static INSTALL_QR: std::sync::LazyLock<Option<qrcode::QrCode>> =
                    std::sync::LazyLock::new(|| qrcode::QrCode::new(ANDROID_URL).ok());
                card.items_center()
                    .child(heading("Control sharing from your phone"))
                    .child("Your computer runs the models. Pause sharing from the optional Android app.")
                    .when_some(INSTALL_QR.clone(), |c, qr| c.child(sheets::qr_grid(qr)))
                    .child(label("Scan with your phone’s camera to install the Android app.", p))
                    .child(ANDROID_URL)
                    .child(label("Already installed? Choose Pair a phone below, or pair later in Settings.", p))
            }
        };
        let footer = row()
            .border_t_1()
            .border_color(p.line)
            .pt(px(12.))
            .when(step > 0, |r| {
                r.child(button("back", "Back", cx, move |v, _| v.go_to_step(step - 1)).bg(p.key))
            })
            .child(space())
            .when(phone, |r| {
                r.child(button("skip-phone", "Skip", cx, |v, _| v.complete_setup(false)).bg(p.key))
            })
            .child(primary(
                "continue",
                if phone {
                    "Pair a phone"
                } else if step == 2 && self.s.group_busy {
                    if self.s.onboarding_collective_tab == 1 {
                        "Joining…"
                    } else {
                        "Creating…"
                    }
                } else {
                    "Continue"
                },
                p,
                cx,
                move |v, cx| {
                    if phone {
                        v.complete_setup(true)
                    } else if step == 2 {
                        if !v.s.data.collectives.is_empty() {
                            v.s.group_busy = false;
                            v.s.advance_after_group = false;
                            v.paste = Some(String::new());
                            v.fill_group = Some(String::new());
                            v.go_to_step(3);
                            return;
                        }
                        if v.s.group_busy {
                            v.s.advance_after_group = true;
                            return;
                        }
                        if v.s.onboarding_collective_tab == 0
                            && !v.collective_name.read(cx).value().trim().is_empty()
                        {
                            v.create(cx);
                            v.s.advance_after_group = v.s.group_busy;
                        } else if v.s.onboarding_collective_tab == 1
                            && sheets::valid_ticket(v.ticket.read(cx).value().trim()).is_some()
                        {
                            v.join(cx);
                            v.s.advance_after_group = v.s.group_busy;
                        } else {
                            v.go_to_step(3);
                        }
                    } else if step != 0 || v.save_name(cx) {
                        if step == 1 {
                            v.clipboard_ticket = cx
                                .read_from_clipboard()
                                .and_then(|item| item.text())
                                .map(|s| s.trim().to_owned())
                                .filter(|s| sheets::valid_ticket(s).is_some());
                        }
                        v.go_to_step(step + 1)
                    }
                },
            ));
        div().size_full().bg(p.paper).child(
            col()
                .max_w(px(720.))
                .h_full()
                .mx_auto()
                .py(px(20.))
                .px(px(16.))
                .child(bar)
                .child(progress)
                .child(
                    div()
                        .id(("step", step))
                        .min_h_0()
                        .flex_1()
                        .overflow_x_hidden()
                        .overflow_y_scroll()
                        .child(card),
                )
                .child(footer),
        )
    }
}
