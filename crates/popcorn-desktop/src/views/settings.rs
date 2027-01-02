use super::*;

fn segmented(
    id: &'static str,
    labels: [&'static str; 2],
    selected: bool,
    p: Palette,
    cx: &Cx,
    action: fn(&mut Desktop, &mut Cx),
) -> Div {
    row()
        .rounded_full()
        .bg(p.key)
        .p(px(3.))
        .gap(px(2.))
        .children(labels.into_iter().enumerate().map(|(i, name)| {
            let active = selected == (i == 1);
            button((id, i), name, cx, move |v, cx| {
                if !active {
                    action(v, cx)
                }
            })
            .h(px(30.))
            .when(active, |b| {
                b.bg(p.raised)
                    .text_color(p.blue)
                    .border_1()
                    .border_color(p.float)
                    .shadow_sm()
            })
        }))
}
impl Desktop {
    pub(super) fn save_prefs(&mut self, message: &str) {
        self.s.message = if services::data_dir().is_some_and(|d| self.prefs.save(&d).is_ok()) {
            message.into()
        } else {
            "Couldn’t save preferences".into()
        };
    }
    pub(super) fn install(&mut self) {
        if let UpdateState::Available(info) = &self.s.update
            && let (Some(name), Some(url)) = (&info.asset_name, &info.download_url)
        {
            self.silent_check = false;
            self.send(Command::InstallUpdate(name.clone(), url.clone()));
        }
    }
    pub(super) fn update_banner(&self, p: Palette, cx: &Cx) -> Option<Div> {
        let UpdateState::Available(info) = &self.s.update else {
            return None;
        };
        if self.s.later || self.s.page == Page::Settings {
            return None;
        }
        Some(
            row()
                .flex_wrap()
                .px(px(28.))
                .py(px(10.))
                .bg(p.selected)
                .text_color(p.on_key)
                .child(title(format!("Update v{} available", info.latest)).text_size(px(15.)))
                .child(space())
                .when(info.download_url.is_some(), |r| {
                    r.child(primary("banner-install", "Update now", p, cx, |v, _| {
                        v.install()
                    }))
                })
                .when(info.download_url.is_none(), |r| {
                    r.child(label("No installer for this computer", p))
                })
                .child(
                    button("later", "Later", cx, |v, _| {
                        v.s.later = true;
                    })
                    .bg(p.subcard),
                ),
        )
    }
    fn updates(&self, p: Palette, cx: &Cx) -> Div {
        let state = &self.s.update;
        let busy = matches!(
            state,
            UpdateState::Checking | UpdateState::Downloading | UpdateState::Installing
        );
        let auto = self.prefs.auto_update;
        let version = match state {
            UpdateState::Available(info) => info.current.as_str(),
            _ => services::VERSION,
        };
        let node_version = &self.s.node().node_version;
        let mut card = self.motion.card(Area::Updates, p).child(
            row()
                .flex_wrap()
                .child(title("Updates").text_size(px(16.)))
                .child(tag(format!("v{version}"), p.muted, p.key).font_family(MONO))
                .when(
                    !node_version.is_empty() && node_version != services::VERSION,
                    |r| {
                        r.child(tag(
                            format!("Node v{node_version} (restart to sync)"),
                            p.amber,
                            p.warn,
                        ))
                    },
                ),
        );
        let mut status = row()
            .flex_wrap()
            .child(match state {
                UpdateState::UpToDate | UpdateState::RestartRequired => {
                    tag(state.label(), p.green, p.good)
                }
                UpdateState::Error(_) => tag(state.label(), p.red, p.danger).whitespace_normal(),
                UpdateState::Available(_) => tag(state.label(), p.on_key, p.selected),
                _ => tag(state.label(), p.amber, p.warn),
            })
            .child(space())
            .when(!busy, |r| {
                r.child(
                    button("update", "Check now", cx, |v, _| {
                        v.send(Command::CheckUpdate { silent: false })
                    })
                    .bg(p.key),
                )
            });
        if let UpdateState::Available(info) = state {
            if !info.notes.is_empty() {
                card = card.child(label(info.notes.clone(), p));
            }
            if info.download_url.is_some() {
                status = status.child(primary("install", "Update now", p, cx, |v, _| v.install()));
            } else {
                card = card.child(label("No installer for this computer", p)).when(
                    info.html_url.starts_with("https://"),
                    |c| {
                        let url = info.html_url.clone();
                        c.child(
                            button("release", "Copy release link", cx, move |v, cx| {
                                copy(cx, url.clone());
                                v.s.message = "Link copied".into();
                            })
                            .bg(p.key),
                        )
                    },
                );
            }
        }
        card.child(status).child(separator(p)).child(
            row().child("Auto-update").child(space()).child(segmented(
                "auto",
                ["Off", "On"],
                auto,
                p,
                cx,
                |v, _| {
                    v.motion.flash(Area::Updates);
                    v.prefs.auto_update = !v.prefs.auto_update;
                    v.save_prefs(if v.prefs.auto_update {
                        "Auto-update on"
                    } else {
                        "Auto-update off"
                    });
                    if v.prefs.auto_update {
                        v.install();
                    }
                },
            )),
        )
    }
    pub(super) fn profiles(&self, p: Palette, cx: &Cx) -> Div {
        let profile = &self.s.node().profile;
        row()
            .flex_wrap()
            .gap(px(6.))
            .children(
                onboarding::PROFILES
                    .into_iter()
                    .enumerate()
                    .map(|(i, (name, desc))| {
                        let active = profile == name;
                        click(
                            ("mode", i),
                            col()
                                .gap(px(2.))
                                .min_w(px(126.))
                                .flex_1()
                                .px(px(14.))
                                .py(px(10.))
                                .rounded(px(12.))
                                .bg(if active { p.selected } else { p.subcard })
                                .text_color(if active { p.on_key } else { p.ink })
                                .child(title(name).text_size(px(14.)))
                                .child(label(desc, p).when(active, |l| l.text_color(p.muted_key))),
                            cx,
                            move |v, _| {
                                if !active {
                                    v.send(Command::SetProfile(name.into()))
                                }
                            },
                        )
                    }),
            )
    }
    pub(super) fn tool_list(&self, p: Palette) -> Div {
        row()
            .gap(px(6.))
            .flex_wrap()
            .children(self.s.harness_status.iter().map(|(name, found)| {
                if *found {
                    tag(format!("{name} · Installed"), p.green, p.good)
                } else {
                    tag(format!("{name} · Not found"), p.muted, p.key)
                }
            }))
    }
    pub(super) fn settings_form(&self, p: Palette, cx: &Cx) -> Div {
        let d = self.s.node();
        let autostart = match self.s.data.autostart {
            Some(true) => "On",
            Some(false) => "Off",
            None => "Unknown",
        };
        col()
            .child(
                self.motion
                    .card(Area::Name, p)
                    .child(title("This Computer").text_size(px(16.)))
                    .child(
                        row()
                            .child("Name")
                            .child(div().flex_1().child(Input::new(&self.alias)))
                            .child(primary("save", "Save", p, cx, |v, cx| {
                                v.save_name(cx);
                            })),
                    )
                    .child(separator(p))
                    .child(
                        row()
                            .flex_wrap()
                            .child(hardware_tile(&d.targets_summary, p))
                            .child(d.targets_summary.clone())
                            .child(space())
                            .child(label(format!("Autostart · {autostart}"), p))
                            .child(
                                button("pair-mobile", "Pair a phone", cx, |v, _| {
                                    v.pair_phone(v.s.collective);
                                })
                                .bg(p.key),
                            ),
                    ),
            )
            .child(
                self.motion
                    .card(Area::Sharing, p)
                    .child(title("Sharing & Quiet Hours").text_size(px(16.)))
                    .child(self.profiles(p, cx))
                    .child(separator(p))
                    .child(self.quiet(p, cx)),
            )
            .child(self.updates(p, cx))
            .child(
                self.motion
                    .card(Area::Tools, p)
                    .child(title("AI Tools").text_size(px(16.)))
                    .child(self.tool_list(p))
                    .child(self.connect(p, cx)),
            )
            .child(
                self.motion
                    .card(Area::Appearance, p)
                    .child(title("Appearance & Setup").text_size(px(16.)))
                    .child(
                        row()
                            .flex_wrap()
                            .child(segmented(
                                "theme",
                                ["Light", "Dark"],
                                self.s.dark,
                                p,
                                cx,
                                Desktop::theme,
                            ))
                            .child(space())
                            .when(!self.s.data.onboarding_completed, |r| {
                                let step = self.s.onboarding_step;
                                r.child(primary(
                                    "resume",
                                    format!(
                                        "Resume setup (Step {} of {})",
                                        step + 1,
                                        SETUP_STEPS.len()
                                    ),
                                    p,
                                    cx,
                                    move |v, _| v.setup(step),
                                ))
                            })
                            .child(
                                button(
                                    "guide",
                                    if self.s.data.onboarding_completed {
                                        "Run Setup Guide"
                                    } else {
                                        "Start from Step 1"
                                    },
                                    cx,
                                    |v, _| v.setup(0),
                                )
                                .bg(p.key),
                            ),
                    ),
            )
    }
}
