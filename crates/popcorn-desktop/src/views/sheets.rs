use super::*;
use popcorn_pqc::qr::QrCommitment;

fn grid(code: QrCommitment) -> Option<impl IntoElement> {
    let matrix = code.matrix().ok()?;
    let width = matrix.width();
    let side = px((width + 8) as f32 * 4.);
    Some(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                window.paint_quad(fill(bounds, rgb(0xffffff)));
                for (i, color) in matrix.into_colors().into_iter().enumerate() {
                    if color.select(true, false) {
                        let offset = point(
                            px(((i % width + 4) * 4) as f32),
                            px(((i / width + 4) * 4) as f32),
                        );
                        window.paint_quad(fill(
                            Bounds::new(bounds.origin + offset, size(px(4.), px(4.))),
                            rgb(0),
                        ));
                    }
                }
            },
        )
        .size(side),
    )
}
impl Desktop {
    pub(super) fn invite(&mut self, index: usize) {
        self.s.collective = index;
        self.s.pairing = false;
        self.s.sheet = Sheet::QrInvite;
        self.s.qr = None;
        if self.s.live {
            if let Some(group) = self.s.data.collectives.get(index) {
                self.send(Command::Invite(group.id.clone()));
            }
        } else {
            // Expired, empty commitments cannot grant membership.
            let mut bytes = [0; 146];
            bytes[..4].copy_from_slice(b"PC\x01\x10");
            self.s.qr = QrCommitment::decode(&bytes).ok().map(|qr| qr.to_token());
        }
    }
    pub(super) fn sheet(&self, p: Palette, cx: &Cx) -> Div {
        let mut sheet = col()
            .w(px(540.))
            .p(px(24.))
            .rounded_t(px(24.))
            .rounded_b(px(18.))
            .bg(p.raised)
            .child(
                div()
                    .w(px(38.))
                    .h(px(4.))
                    .rounded_full()
                    .bg(p.line)
                    .mx_auto(),
            );
        let d = self.s.node();
        sheet = match self.s.sheet {
            Sheet::Settings => sheet
                .child(title("Settings"))
                .child(
                    row().child("Appearance").child(space()).child(
                        button(
                            "appearance",
                            if self.s.dark { "Use Light" } else { "Use Dark" },
                            cx,
                            |v, cx| v.theme(cx),
                        )
                        .bg(p.key),
                    ),
                )
                .child(
                    row()
                        .child("Quiet Hours")
                        .child(space())
                        .child(mono(d.quiet.clone())),
                )
                .child(
                    row()
                        .child(div().flex_1().child(Input::new(&self.hours)))
                        .child(
                            button("quiet", "Replace daily hours", cx, |v, cx| {
                                let raw = v.hours.read(cx).value();
                                if let Some((start, end)) = daily_hours(&raw) {
                                    if v.s.live {
                                        v.send(Command::Quiet(start, end));
                                    } else {
                                        v.s.data.devices[v.s.selected].quiet = raw.to_string();
                                    }
                                } else {
                                    v.s.message = "Enter HH:MM–HH:MM".into();
                                }
                            })
                            .bg(p.key),
                        ),
                )
                .child(
                    row()
                        .child("Graphical-session autostart")
                        .child(space())
                        .child(label(
                            match self.s.data.autostart {
                                Some(true) => "Enabled",
                                Some(false) => "Off",
                                None => "Unknown",
                            },
                            p,
                        )),
                )
                .child(
                    row()
                        .child(label(
                            if self.s.update_status.is_empty() {
                                self.s.data.updater.clone().unwrap_or_else(|| {
                                    format!("Popcorn {}", env!("CARGO_PKG_VERSION"))
                                })
                            } else {
                                self.s.update_status.clone()
                            },
                            p,
                        ))
                        .child(space())
                        .child(
                            button("check", "Check for updates", cx, |v, _| {
                                v.send(Command::Update)
                            })
                            .bg(p.key),
                        ),
                )
                .child(
                    button("setup", "Onboarding", cx, |v, _| {
                        v.s.sheet = Sheet::Onboarding
                    })
                    .bg(p.key),
                ),
            Sheet::Onboarding => sheet
                .child(title("Set up Popcorn"))
                .child(label(
                    if self.s.live {
                        "Member identity managed by this Node"
                    } else {
                        "Sample data · Connect a Node to set up sharing"
                    },
                    p,
                ))
                .child(
                    button("pair", "Show pairing QR from clipboard", cx, |v, cx| {
                        let code = cx
                            .read_from_clipboard()
                            .and_then(|item| item.text())
                            .and_then(|s| QrCommitment::from_token(s.trim()).ok());
                        if let Some(qr) = code.filter(|q| {
                            q.purpose != popcorn_pqc::QrPurpose::InviteTicket
                                && q.expires_at_unix > chrono::Utc::now().timestamp() as u64
                        }) {
                            v.s.qr = Some(qr.to_token());
                            v.s.pairing = true;
                            v.s.sheet = Sheet::QrInvite;
                        } else {
                            v.s.message = "No valid pairing code on clipboard".into();
                        }
                    })
                    .bg(p.key),
                )
                .child(label(
                    format!("{} · {} · {}", d.target, d.profile, d.quiet),
                    p,
                ))
                .child(
                    button("hours", "Review Quiet Hours", cx, |v, _| {
                        v.s.sheet = Sheet::Settings
                    })
                    .bg(p.key),
                )
                .child(Input::new(&self.collective_name).h(px(44.)))
                .child(
                    button("create", "Create Collective", cx, |v, cx| {
                        let name = v.collective_name.read(cx).value().trim().to_string();
                        if !name.is_empty() {
                            v.send(Command::Create(name));
                            v.s.navigate(Page::Home);
                        }
                    })
                    .bg(p.fill)
                    .text_color(rgb(0xffffff)),
                )
                .child(
                    button("starter", "Storage and starter models", cx, |v, _| {
                        v.s.navigate(Page::Models)
                    })
                    .bg(p.key),
                )
                .child(
                    button("harness", "Harness endpoints", cx, |v, _| {
                        v.s.navigate(Page::Endpoints)
                    })
                    .bg(p.key),
                )
                .child(label(self.s.message.clone(), p)),
            Sheet::QrInvite => sheet
                .child(title("146-Byte QR Invite / Pairing"))
                .child(label(
                    if self.s.pairing {
                        "Pairing code from clipboard · Share privately".into()
                    } else if self.s.live {
                        self.s
                            .data
                            .collectives
                            .get(self.s.collective)
                            .map_or("No Collective selected".into(), |g| {
                                format!("Invite Ticket · {}", g.name)
                            })
                    } else {
                        "Sample data · This code cannot join a Collective".into()
                    },
                    p,
                ))
                .children(
                    self.s
                        .qr
                        .as_deref()
                        .and_then(|t| QrCommitment::from_token(t).ok())
                        .filter(|q| {
                            !self.s.live
                                || q.expires_at_unix > chrono::Utc::now().timestamp() as u64
                        })
                        .and_then(grid)
                        .map(|g| row().justify_center().child(g)),
                )
                .when(self.s.qr.is_none(), |b| {
                    b.child(label(self.s.message.clone(), p))
                }),
            Sheet::RequestModel => {
                let mut choices = row().flex_wrap();
                for (i, g) in self.s.data.collectives.iter().enumerate() {
                    choices = choices.child(
                        button(("collective", i), g.name.clone(), cx, move |v, _| {
                            v.s.collective = i
                        })
                        .bg(if i == self.s.collective {
                            p.selected
                        } else {
                            p.key
                        }),
                    );
                }
                sheet
                    .child(title("Request Model from Collective"))
                    .child(label("One hosting Node · Expires in 14 days", p))
                    .child(choices)
                    .when(self.s.data.collectives.is_empty(), |b| {
                        b.child(label("Join a Collective to request a model.", p))
                    })
                    .child(Input::new(&self.request).h(px(44.)))
                    .child(
                        button(
                            "submit",
                            if self.s.live {
                                "Send Model Request"
                            } else {
                                "Preview sample request"
                            },
                            cx,
                            |v, cx| {
                                let model = v.request.read(cx).value().trim().to_owned();
                                if !model.is_empty()
                                    && let Some(group) = v.s.data.collectives.get(v.s.collective)
                                {
                                    let descriptor =
                                        v.s.extra
                                            .iter()
                                            .flatten()
                                            .chain(v.s.data.models.iter())
                                            .find(|m| m.id == model || m.name == model)
                                            .and_then(|m| m.descriptor.clone());
                                    let id = group.id.clone();
                                    v.send(match descriptor {
                                        Some(m) => Command::Propose(id, Box::new(m)),
                                        None => Command::Request(id, model),
                                    });
                                    v.s.sheet = Sheet::None;
                                }
                            },
                        )
                        .bg(p.fill)
                        .text_color(rgb(0xffffff)),
                    )
            }
            Sheet::None => sheet,
        };
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x0000005c))
            .flex()
            .items_end()
            .justify_center()
            .pb(px(16.))
            .child(
                sheet.child(
                    button("dismiss", "Close", cx, |v, _| {
                        v.s.sheet = Sheet::None;
                        v.s.qr = None;
                    })
                    .bg(p.key),
                ),
            )
    }
}

fn daily_hours(raw: &str) -> Option<(u16, u16)> {
    let (start, end) = raw.split_once(['-', '–'])?;
    let minute = |s: &str| {
        let t = chrono::NaiveTime::parse_from_str(s.trim(), "%H:%M").ok()?;
        use chrono::Timelike;
        Some((t.hour() * 60 + t.minute()) as u16)
    };
    let pair = (minute(start)?, minute(end)?);
    (pair.0 != pair.1).then_some(pair)
}
