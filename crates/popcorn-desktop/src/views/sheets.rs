use super::*;
use models::{matches_query, model_size, sort_models, trust_badge};
use popcorn_pqc::qr::QrCommitment;

fn grid(code: QrCommitment) -> Option<impl IntoElement> {
    let matrix = code.matrix().ok()?;
    let width = matrix.width();
    let scale = (300 / (width + 8)).clamp(1, 4);
    let side = px(((width + 8) * scale) as f32);
    Some(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                window.paint_quad(fill(bounds, rgb(0xffffff)));
                for (i, color) in matrix.into_colors().into_iter().enumerate() {
                    if color.select(true, false) {
                        let offset = point(
                            px(((i % width + 4) * scale) as f32),
                            px(((i / width + 4) * scale) as f32),
                        );
                        window.paint_quad(fill(
                            Bounds::new(
                                bounds.origin + offset,
                                size(px(scale as f32), px(scale as f32)),
                            ),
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
    pub(super) fn join(&mut self, cx: &Cx) {
        let token = self.ticket.read(cx).value().trim().to_owned();
        if valid_ticket(&token).is_some() {
            self.send(Command::JoinCollective(token))
        } else {
            self.s.message = "Invalid or expired invite.".into();
            self.motion.notify(self.s.message.clone(), ToastKind::Error);
        }
    }

    pub(super) fn create(&mut self, cx: &Cx) {
        let name = self.collective_name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            self.s.message = "Enter a Collective name first.".into();
            self.motion.notify(self.s.message.clone(), ToastKind::Error);
        } else {
            self.send(Command::Create(name))
        }
    }

    pub(super) fn apply_hours(&mut self, cx: &Cx) {
        if let Some((a, b)) = daily_hours(&self.hours.read(cx).value()) {
            self.send(Command::Quiet(a, b));
            self.s.quiet_custom_open = false
        } else {
            self.s.message = "Use different times, like 23:00–07:00".into();
            self.motion.notify(self.s.message.clone(), ToastKind::Error);
        }
    }

    pub(super) fn invite(&mut self, index: usize) {
        self.s.collective = index;
        self.s.invite_tab = 0;
        self.s.qr = None;
        if !self.s.onboarding_active {
            self.s.sheet = Sheet::QrInvite
        }
        if let Some(g) = self.s.data.collectives.get(index) {
            self.s.invite_generation += 1;
            self.send(Command::Invite(
                g.id.clone(),
                self.s.confirm_on_redeem,
                self.s.invite_generation,
            ))
        }
    }
    pub(super) fn pair_phone(&mut self, index: usize) {
        self.s.sheet = Sheet::PairMobile;
        self.s.qr = None;
        self.s.collective = index;
        self.s.invite_generation += 1;
        self.s.invite_loading = false;
        if self.s.live
            && let Some(group) = self.s.data.collectives.get(index)
        {
            self.send(Command::PairPhone(
                group.id.clone(),
                self.s.invite_generation,
            ));
        }
    }

    fn phone_card(&self, p: Palette, cx: &Cx) -> Div {
        let mut card = col().items_center().child(title("Pair a phone"));
        if !self.s.live {
            return card.child(label("Waiting for Popcorn to connect to this computer.", p));
        }
        let Some(group) = self.s.data.collectives.get(self.s.collective) else {
            return card
                .child(label("Create a Collective to pair your phone.", p))
                .child(self.create_form(p, cx).w_full());
        };
        if self.s.data.collectives.len() > 1 {
            card = card.child(self.groups_selector(p, cx, false));
        }
        if self.s.invite_loading {
            return card.child(label("Preparing your code…", p));
        }
        let retry = button("refresh-phone", "Get a new code", cx, |v, _| {
            v.pair_phone(v.s.collective)
        })
        .bg(p.key);
        let Some(qr) = self.s.qr.as_deref().and_then(valid_pairing) else {
            let text = if self.s.qr.is_some() {
                "This code has expired."
            } else {
                "Couldn’t create a code. Check that Popcorn is up to date."
            };
            return card.child(label(text, p)).child(retry);
        };
        let request = format!("phone-{}", popcorn_core::sha256_hex(&qr.object_commitment));
        if group.pending_redemptions.contains(&request) {
            let allow = Command::Confirm(group.id.clone(), request.clone(), true);
            let deny = Command::Confirm(group.id.clone(), request, false);
            return card
                .child(title("Allow this phone to control Popcorn?"))
                .child(label(
                    format!(
                        "Only approve if you just scanned the code for {}.",
                        group.name
                    ),
                    p,
                ))
                .child(
                    row()
                        .child(
                            button("deny-phone", "Deny", cx, move |v, _| {
                                v.send(deny.clone());
                                v.dismiss();
                            })
                            .bg(p.subcard),
                        )
                        .child(primary("allow-phone", "Pair phone", p, cx, move |v, _| {
                            v.send(allow.clone());
                            v.dismiss();
                        })),
                );
        }
        if let Some(code) = grid(qr) {
            card = card
                .child(label("Open Popcorn on your phone and scan this code.", p))
                .child(
                    row()
                        .size(px(312.))
                        .justify_center()
                        .bg(rgb(0xffffff))
                        .rounded(px(12.))
                        .child(code),
                )
                .child(label(
                    "Use the same Wi-Fi. This code expires in two minutes.",
                    p,
                ));
        }
        card.child(retry)
    }

    pub(super) fn quiet(&self, p: Palette, cx: &Cx) -> Div {
        let schedule = &self.s.node().quiet_schedule;
        let mut chips = row().flex_wrap().gap(px(6.));
        for (i, (name, value)) in [
            ("Off", "Off"),
            ("11 PM – 7 AM", "23:00–07:00"),
            ("9 AM – 5 PM", "Weekdays 9 AM – 5 PM"),
            ("Custom", "Custom schedule"),
        ]
        .into_iter()
        .enumerate()
        {
            chips = chips.child(chip(
                ("quiet", i),
                name,
                if self.s.quiet_custom_open {
                    i == 3
                } else {
                    schedule == value
                        || (i == 3
                            && !matches!(
                                schedule.as_str(),
                                "Off" | "23:00–07:00" | "Weekdays 9 AM – 5 PM"
                            ))
                },
                p,
                cx,
                move |v, _| {
                    v.s.quiet_custom_open = i == 3 && !v.s.quiet_custom_open;
                    match i {
                        0 => v.send(Command::ClearQuiet),
                        1 => v.send(Command::Quiet(1380, 420)),
                        2 => v.send(Command::Workdays),
                        _ => {}
                    }
                },
            ));
        }
        col()
            .gap(px(8.))
            .child(
                row()
                    .flex_wrap()
                    .child("Quiet Hours")
                    .child(mono(schedule.clone()).text_color(p.muted)),
            )
            .child(chips)
            .when(self.s.quiet_custom_open, |c| {
                c.child(
                    row()
                        .child("Every day")
                        .child(div().flex_1().child(Input::new(&self.hours)))
                        .child(primary("apply", "Apply", p, cx, |v, cx| v.apply_hours(cx))),
                )
            })
    }
    pub(super) fn save_name(&mut self, cx: &Cx) -> bool {
        let value = self.alias.read(cx).value().trim().to_owned();
        if value.is_empty() {
            self.s.message = "Give this computer a name first.".into();
            self.motion.notify(self.s.message.clone(), ToastKind::Error);
            return false;
        }
        if value != self.s.node().name {
            self.send(Command::RenameNode(value))
        }
        true
    }
    pub(super) fn create_form(&self, p: Palette, cx: &Cx) -> Div {
        row()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.collective_name)),
            )
            .child(primary(
                "create",
                if self.s.group_busy {
                    "Creating…"
                } else {
                    "Create Collective"
                },
                p,
                cx,
                |v, cx| v.create(cx),
            ))
    }
    pub(super) fn join_form(&self, p: Palette, cx: &Cx) -> Div {
        col()
            .child(label("Paste a private invite.", p))
            .child(Input::new(&self.ticket))
            .child(
                row()
                    .child(
                        button("paste", "Paste from Clipboard", cx, |v, cx| {
                            v.paste = cx
                                .read_from_clipboard()
                                .and_then(|c| c.text())
                                .map(|s| s.trim().to_owned())
                                .filter(|s| valid_ticket(s).is_some());
                            if v.paste.is_none() {
                                v.s.message = "Copy a valid invite first.".into();
                                v.motion.notify(v.s.message.clone(), ToastKind::Error);
                            }
                        })
                        .bg(p.key),
                    )
                    .child(space())
                    .child(primary(
                        "join",
                        if self.s.group_busy {
                            "Joining…"
                        } else {
                            "Join Collective"
                        },
                        p,
                        cx,
                        |v, cx| v.join(cx),
                    )),
            )
    }
    pub(super) fn ticket_card(&self, p: Palette, cx: &Cx) -> Div {
        let group = self.s.data.collectives.get(self.s.collective);
        let card = col().items_center().when_some(group, |c, g| {
            c.child(title(g.name.clone()).text_size(px(16.)))
        });
        let card = card.child(row().child("Require my approval").child(chip(
            "approval",
            if self.s.confirm_on_redeem {
                "On"
            } else {
                "Off"
            },
            self.s.confirm_on_redeem,
            p,
            cx,
            |v, _| {
                v.s.confirm_on_redeem = !v.s.confirm_on_redeem;
                v.invite(v.s.collective);
            },
        )));
        if self.s.invite_loading {
            return card
                .child(
                    col()
                        .size(px(312.))
                        .rounded(px(12.))
                        .bg(p.subcard)
                        .items_center()
                        .justify_center()
                        .child(label("Creating invite…", p)),
                )
                .child(label("Expires in 15 min", p))
                .child(div().h(px(38.)));
        }
        if let Some(qr) = self.s.qr.as_deref().and_then(valid_ticket).and_then(grid) {
            card.child(
                row()
                    .size(px(312.))
                    .justify_center()
                    .bg(rgb(0xffffff))
                    .rounded(px(12.))
                    .child(qr),
            )
            .child(label("Expires in 15 min", p))
            .child(primary(
                "copy-ticket",
                "Copy Invite Ticket",
                p,
                cx,
                |v, cx| {
                    if let Some(token) = &v.s.qr
                        && valid_ticket(token).is_some()
                    {
                        copy(cx, token.clone());

                        v.s.message = "Invite Ticket copied.".into()
                    }
                },
            ))
        } else {
            card.child(
                button("new-ticket", "Get a new Invite Ticket", cx, |v, _| {
                    v.invite(v.s.collective)
                })
                .bg(p.key),
            )
        }
    }
    fn groups_selector(&self, p: Palette, cx: &Cx, invite: bool) -> Div {
        row()
            .flex_wrap()
            .children(self.s.data.collectives.iter().enumerate().map(|(i, g)| {
                chip(
                    ("selector", i),
                    g.name.clone(),
                    i == self.s.collective,
                    p,
                    cx,
                    move |v, _| {
                        if v.s.sheet == Sheet::PairMobile {
                            v.pair_phone(i)
                        } else if invite {
                            v.invite(i)
                        } else {
                            v.s.collective = i
                        }
                    },
                )
            }))
    }
    pub(super) fn open_request(&mut self, model: Option<Model>) {
        self.fill_request = Some(model.as_ref().map_or_else(String::new, |m| m.name.clone()));
        self.selection = model;
        self.s.sheet = Sheet::RequestModel;
    }
    pub(super) fn dismiss(&mut self) {
        self.s.sheet = Sheet::None;
        self.s.qr = None;
        self.s.invite_generation += 1;
        self.s.invite_loading = false;
        self.selection = None;
    }
    fn request_form(&self, p: Palette, cx: &Cx) -> Div {
        let mut form = col().child(title("Request a Model"));
        let groups = &self.s.data.collectives;
        if groups.is_empty() {
            return form.child("Join or create a group first").child(
                row()
                    .child(primary("join-first", "Join with Invite", p, cx, |v, _| {
                        v.s.sheet = Sheet::JoinCollective
                    }))
                    .child(
                        button("create-first", "Create Collective", cx, |v, _| {
                            v.s.sheet = Sheet::CreateCollective
                        })
                        .bg(p.subcard),
                    ),
            );
        }
        form = form
            .child(if groups.len() == 1 {
                label(format!("For: {}", groups[0].name), p)
            } else {
                self.groups_selector(p, cx, false)
            })
            .child(
                row()
                    .child(div().flex_1().min_w_0().child(Input::new(&self.request)))
                    .child(
                        button("hf-dialog", "Search Hugging Face", cx, |v, cx| {
                            v.selection = None;
                            v.load_catalog(1, v.request.read(cx).value().to_string())
                        })
                        .bg(p.selected)
                        .text_color(p.on_key),
                    ),
            )
            .child(self.sort_bar("req-sort", true, p, cx));
        if self.s.searching {
            form = form.child(label("Searching Hugging Face…", p));
        }
        let active_group = groups.get(self.s.collective);
        if let Some(m) = &self.selection {
            form = form.child(
                row()
                    .flex_wrap()
                    .when_some(trust_badge(m, p), |r, b| r.child(b))
                    .child(tag(
                        if m.repo.is_empty() {
                            format!("Source: {}", m.catalog)
                        } else {
                            m.repo.clone()
                        },
                        p.on_key,
                        p.selected,
                    ))
                    .child(mono(model_size(m.size_gb)))
                    .when_some(
                        self.nodes_badge(m.size_gb, Some(m), active_group, p),
                        |r, b| r.child(b),
                    )
                    .child(space())
                    .child(
                        button("clear-pick", "Change", cx, |v, _| {
                            v.selection = None;
                            v.fill_request = Some(String::new());
                        })
                        .h(px(30.))
                        .bg(p.subcard),
                    ),
            );
        } else {
            let raw_q = self.request.read(cx).value().trim().to_owned();
            let exact_hf = !raw_q.is_empty() && raw_q.eq_ignore_ascii_case(self.s.hf_query.trim());
            let mut seen = std::collections::HashSet::new();
            let mut candidates: Vec<_> = self.s.extra[0]
                .iter()
                .filter(|m| exact_hf || matches_query(m, &raw_q))
                .chain(
                    self.s.extra[1]
                        .iter()
                        .chain(&self.s.data.models)
                        .filter(|m| matches_query(m, &raw_q)),
                )
                .filter(|m| seen.insert((m.id.as_str(), m.sha256.as_str())))
                .collect();
            sort_models(&mut candidates, self.s.model_sort, self.s.target_id());
            let mut list = col().gap(px(4.));
            let count = candidates.len();
            for (i, m) in candidates.into_iter().enumerate() {
                let picked = m.clone();
                let sub = if m.repo.is_empty() {
                    m.catalog.clone()
                } else {
                    format!("{} · {}", m.repo, m.catalog)
                };
                list = list.child(click(
                    ("suggest", i),
                    row()
                        .flex_wrap()
                        .gap(px(6.))
                        .rounded(px(10.))
                        .p(px(9.))
                        .bg(p.subcard)
                        .child(
                            col()
                                .flex_1()
                                .min_w(px(180.))
                                .gap(px(2.))
                                .child(
                                    row()
                                        .flex_wrap()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .truncate()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(friendly(&m.name, "Model")),
                                        )
                                        .when_some(trust_badge(m, p), |r, b| r.child(b)),
                                )
                                .child(div().truncate().child(label(sub, p))),
                        )
                        .child(mono(model_size(m.size_gb)))
                        .when_some(
                            self.nodes_badge(m.size_gb, Some(m), active_group, p),
                            |r, b| r.child(b),
                        ),
                    cx,
                    move |v, _| v.open_request(Some(picked.clone())),
                ));
            }
            if count == 0 && !self.s.searching {
                form = form.child(label("No models found", p));
            }
            form = form.child(
                div()
                    .id("suggestions")
                    .max_h(px(234.))
                    .overflow_y_scroll()
                    .child(list),
            );
        }
        form.child(label("Requests expire after 14 days.", p))
            .child(primary("request", "Send Model Request", p, cx, |v, cx| {
                let name = v.request.read(cx).value().trim().to_owned();
                let q = name.to_lowercase();
                let picked = v.selection.clone().or_else(|| {
                    let all: Vec<_> =
                        v.s.extra
                            .iter()
                            .flatten()
                            .chain(v.s.data.models.iter())
                            .collect();
                    all.iter()
                        .find(|m| m.id == name || m.name.eq_ignore_ascii_case(&name))
                        .copied()
                        .or_else(|| {
                            if q.is_empty() {
                                return None;
                            }
                            let mut matches = all.into_iter().filter(|m| matches_query(m, &name));
                            let first = matches.next()?;
                            matches.next().is_none().then_some(first)
                        })
                        .cloned()
                });
                let Some(model) = picked else {
                    v.s.message = "Pick a model from the list first.".into();
                    v.motion.notify(v.s.message.clone(), ToastKind::Error);
                    return;
                };
                if let Some(g) = v.s.data.collectives.get(v.s.collective) {
                    let cmd = match model.descriptor {
                        Some(m) => Command::Propose(g.id.clone(), Box::new(m)),
                        None => Command::Request(g.id.clone(), model.id),
                    };
                    v.send(cmd);
                    v.dismiss();
                }
            }))
    }
    pub(super) fn sheet(&self, p: Palette, cx: &Cx) -> Div {
        let form = match self.s.sheet {
            Sheet::CreateCollective => col()
                .child(title("New Collective"))
                .child(label("Name your private group.", p))
                .child(self.create_form(p, cx)),
            Sheet::JoinCollective => col()
                .child(title("Join a Collective"))
                .child(self.join_form(p, cx)),
            Sheet::RequestModel => self.request_form(p, cx),
            Sheet::QrInvite => {
                let invite = self.s.invite_tab == 0;
                let tabs = row()
                    .child(chip("show-invite", "Invite", invite, p, cx, |v, _| {
                        v.invite(v.s.collective)
                    }))
                    .child(chip("show-join", "Join", !invite, p, cx, |v, _| {
                        v.s.invite_tab = 1
                    }));
                let content = if !invite {
                    self.join_form(p, cx)
                } else if self.s.data.collectives.is_empty() {
                    col()
                        .child("Start a Collective to invite someone.")
                        .child(primary("new", "Create Collective", p, cx, |v, _| {
                            v.s.sheet = Sheet::CreateCollective
                        }))
                } else {
                    col()
                        .when(self.s.data.collectives.len() > 1, |c| {
                            c.child(self.groups_selector(p, cx, true))
                        })
                        .child(self.ticket_card(p, cx))
                };
                col().child(tabs).child(content)
            }
            Sheet::PairMobile => self.phone_card(p, cx),
            Sheet::None => return div(),
        };
        div()
            .absolute()
            .inset_0()
            .occlude()
            .track_focus(&self.dialog_focus)
            .child(click(
                "backdrop",
                div().absolute().inset_0().bg(rgba(0x00000048)),
                cx,
                |v, _| v.dismiss(),
            ))
            .flex()
            .items_center()
            .justify_center()
            .p(px(16.))
            .child(
                col()
                    .flex_shrink(1.)
                    .max_h(relative(1.))
                    .occlude()
                    .w_full()
                    .max_w(px(560.))
                    .border_1()
                    .border_color(p.line)
                    .p(px(22.))
                    .rounded(px(20.))
                    .relative()
                    .top(px(14. * (1. - self.motion.dialog())))
                    .opacity(self.motion.dialog())
                    .bg(self.motion.tint(Area::Collective, p.panel, p))
                    .child(div().min_h_0().id("form").overflow_y_scroll().child(form))
                    .child(
                        button("dismiss", "×", cx, |v, _| v.dismiss())
                            .absolute()
                            .right(px(12.))
                            .top(px(12.))
                            .size(px(32.))
                            .px_0()
                            .text_size(px(21.))
                            .bg(p.subcard),
                    ),
            )
    }
}
pub(super) fn valid_ticket(t: &str) -> Option<QrCommitment> {
    QrCommitment::from_token(t).ok().filter(|q| {
        q.purpose == popcorn_pqc::QrPurpose::InviteTicket
            && q.expires_at_unix > chrono::Utc::now().timestamp() as u64
    })
}
fn valid_pairing(t: &str) -> Option<QrCommitment> {
    QrCommitment::from_token(t).ok().filter(|q| {
        q.purpose == popcorn_pqc::QrPurpose::MobileAdminRemote
            && q.expires_at_unix > chrono::Utc::now().timestamp() as u64
    })
}
fn daily_hours(raw: &str) -> Option<(u16, u16)> {
    let (start, end) = raw.split_once(['-', '–'])?;
    let minute = |s: &str| {
        let mut s = s.split_whitespace().collect::<String>().to_lowercase();
        let twelve = s.ends_with("am") || s.ends_with("pm");
        if twelve && !s.contains(':') {
            s.insert_str(s.len() - 2, ":00");
        }
        let t =
            chrono::NaiveTime::parse_from_str(&s, if twelve { "%I:%M%P" } else { "%H:%M" }).ok()?;
        use chrono::Timelike;
        Some((t.hour() * 60 + t.minute()) as u16)
    };
    let pair = (minute(start)?, minute(end)?);
    (pair.0 != pair.1).then_some(pair)
}

#[cfg(test)]
mod tests {
    use super::daily_hours;
    #[test]
    fn quiet_hours_validate_daily_ranges() {
        assert_eq!(daily_hours("23:00–07:00"), Some((1380, 420)));
        assert_eq!(daily_hours("09:00 - 17:00"), Some((540, 1020)));
        assert_eq!(daily_hours("10pm-6am"), Some((1320, 360)));
        assert_eq!(daily_hours("10:00 PM - 6:00 AM"), Some((1320, 360)));
        assert_eq!(daily_hours("25:00–08:00"), None);
        assert_eq!(daily_hours("01:00–01:00"), None);
    }
}
