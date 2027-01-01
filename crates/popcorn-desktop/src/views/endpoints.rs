use super::*;
impl Desktop {
    pub(super) fn chat_test(&self, b: &Binding, p: Palette, cx: &Cx) -> Div {
        if !b.is_chat() {
            return div();
        }
        let id = b.binding_id.clone();
        let test = self.s.tests.get(&id);
        let mut line = row().flex_wrap().gap(px(6.));
        if let Some(Some(reply)) = test {
            line = line.child(match reply {
                Ok(text) => label(text.clone(), p).text_color(p.green),
                Err(error) => label(error.clone(), p).text_color(p.red),
            });
        }
        if matches!(test, Some(None)) {
            line.child(tag("Testing…", p.on_key, p.selected))
        } else {
            line.child(
                button(
                    format!("test-{id}"),
                    match test {
                        Some(Some(Ok(_))) => "Retest",
                        Some(Some(Err(_))) => "Retry",
                        _ => "Test",
                    },
                    cx,
                    move |v, _| v.send(Command::TestEndpoint(id.clone())),
                )
                .h(px(32.))
                .bg(p.selected)
                .text_color(p.on_key),
            )
        }
    }
    pub(super) fn connect(&self, p: Palette, cx: &Cx) -> Div {
        col().gap(px(8.)).child(
            row()
                .flex_wrap()
                .gap(px(8.))
                .children(
                    self.s
                        .harness_status
                        .iter()
                        .filter(|(_, found)| *found)
                        .map(|(name, _)| {
                            let cmd = match name.as_str() {
                                "OpenCode" => Command::SyncOpenCode,
                                "Claude Code" => Command::ConnectTool("claude".into()),
                                _ => Command::ConnectTool("codex".into()),
                            };
                            primary(
                                format!("connect-{name}"),
                                if name == "OpenCode" {
                                    "Sync to OpenCode".into()
                                } else {
                                    format!("Connect {name}")
                                },
                                p,
                                cx,
                                move |v, _| v.send(cmd.clone()),
                            )
                        }),
                )
                .when(self.s.data.has_local_token, |r| {
                    r.child(
                        button(
                            "token",
                            if self.s.copied_at.is_some() {
                                "✓ Copied"
                            } else {
                                "Copy API Key"
                            },
                            cx,
                            |v, _| v.send(Command::CopyToken),
                        )
                        .bg(p.key),
                    )
                }),
        )
    }
    pub(super) fn endpoints(&self, p: Palette, cx: &Cx) -> Div {
        let found = groups(&self.s.data.bindings, &self.search.read(cx).value());
        let auto = self.s.expanded.is_none()
            && (found.len() <= 5 || !self.search.read(cx).value().trim().is_empty());
        let mut body = col()
            .child(
                hero(p)
                    .bg(self.motion.tint(Area::Tools, p.tonal, p))
                    .child(title("Quick Connect"))
                    .child("Direct links to each computer and model.")
                    .child(self.connect(p, cx)),
            )
            .when(!self.s.data.bindings.is_empty(), |outer| {
                outer.child(
                    row()
                        .px(px(14.))
                        .h(px(46.))
                        .bg(p.panel)
                        .rounded_full()
                        .border_1()
                        .border_color(p.line)
                        .child(icon("search", p.muted))
                        .child(
                            div()
                                .flex_1()
                                .child(Input::new(&self.search).appearance(false).cleanable(true)),
                        ),
                )
            });
        if found.is_empty() {
            return body.child(if self.s.data.bindings.is_empty() {
                panel(p)
                    .items_start()
                    .child(title("No endpoints yet"))
                    .child("Download a model or join others.")
                    .child(
                        row()
                            .child(primary("browse", "Browse Models", p, cx, |v, _| {
                                v.s.navigate(Page::Models)
                            }))
                            .child(
                                button("join", "Join with Invite", cx, |v, _| {
                                    v.s.sheet = Sheet::JoinCollective
                                })
                                .bg(p.key),
                            ),
                    )
            } else {
                label("No matching models or computers.", p)
            });
        }
        for (i, (model, bindings)) in found.into_iter().enumerate() {
            let open = auto && i == 0 || self.s.expanded.as_deref() == Some(model);
            let name = model.to_owned();
            let display = self.s.model_name(model);
            let computers = bindings
                .iter()
                .map(|b| {
                    if b.node_id.is_empty() {
                        &b.node_alias
                    } else {
                        &b.node_id
                    }
                })
                .collect::<std::collections::HashSet<_>>()
                .len();
            let header = row()
                .min_h(px(38.))
                .child(icon(
                    if open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    p.muted,
                ))
                .child(title(display).min_w_0().truncate().text_size(px(16.)))
                .child(space())
                .child(tag(
                    format!(
                        "{} computer{}",
                        computers,
                        if computers == 1 { "" } else { "s" }
                    ),
                    p.muted,
                    p.key,
                ));
            let mut section = panel(p)
                .when(open, |c| c.bg(self.motion.tint(Area::Endpoint, p.panel, p)))
                .child(click(("group", i), header, cx, move |v, _| {
                    v.s.expanded = Some(if open { String::new() } else { name.clone() });
                    v.s.limit = 30
                }));
            if open {
                for (j, b) in bindings.iter().take(self.s.limit).enumerate() {
                    let url = b.url();
                    let curl = format!(
                        "curl -H \"Authorization: Bearer $POPCORN_LOCAL_TOKEN\" '{url}/models'"
                    );
                    let verified = b.verified.iter().filter_map(|cap| {
                        Some(match cap.as_str() {
                            "chat" => "Chat",
                            "tools" => "Tools",
                            "stream" => "Streaming",
                            "json_schema" => "Structured output",
                            "vision" => "Vision",
                            "embeddings" => "Embeddings",
                            _ => return None,
                        })
                    });
                    let caps = row()
                        .flex_wrap()
                        .gap(px(6.))
                        .children(verified.map(|name| tag(name, p.green, p.good)))
                        .when(!b.state.is_empty(), |r| {
                            r.child(match b.state.as_str() {
                                "Ready" => tag("Ready", p.green, p.good),
                                "Quiet" | "Busy" => tag(b.state.clone(), p.amber, p.warn),
                                _ => tag(b.state.clone(), p.muted, p.key),
                            })
                        })
                        .when_some(b.tok_s, |r, n| r.child(mono(format!("{n:.1} tok/s"))))
                        .when(b.policy_filtered, |r| {
                            r.child(tag("Content filter", p.amber, p.warn))
                        })
                        .child(space())
                        .child(self.chat_test(b, p, cx));
                    section = section
                        .child(separator(p))
                        .child(
                            row()
                                .flex_wrap()
                                .child(hardware_tile(&b.target_label, p))
                                .when(b.local, |r| {
                                    r.child(tag(
                                        if cfg!(target_os = "macos") {
                                            "This Mac"
                                        } else {
                                            "Local"
                                        },
                                        p.on_key,
                                        p.selected,
                                    ))
                                })
                                .child(div().min_w(px(140.)).flex_1().child(format!(
                                    "{} · {} · {}",
                                    b.node_alias,
                                    friendly(&b.target_label, "GPU"),
                                    b.collective_id
                                )))
                                .child(
                                    button(("url", j), "Copy URL", cx, move |v, cx| {
                                        copy(cx, url.clone());

                                        v.s.message = "URL copied.".into()
                                    })
                                    .bg(p.subcard),
                                )
                                .child(
                                    button(("curl", j), "Copy curl", cx, move |v, cx| {
                                        copy(cx, curl.clone());

                                        v.s.message = "curl command copied.".into()
                                    })
                                    .bg(p.subcard),
                                ),
                        )
                        .child(mono(b.url()).text_color(p.muted).truncate())
                        .child(caps)
                }
                if bindings.len() > self.s.limit {
                    section = section
                        .child(button("more", "Show more", cx, |v, _| v.s.limit += 30).bg(p.key))
                }
            }
            body = body.child(section)
        }
        body
    }
}
