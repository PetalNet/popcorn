use super::*;
impl Desktop {
    pub(super) fn endpoints(&self, p: Palette, cx: &Cx) -> Div {
        let found = groups(&self.s.data.bindings, &self.search.read(cx).value());
        let search = row()
            .px(px(14.))
            .h(px(46.))
            .bg(p.paper)
            .rounded_full()
            .border_1()
            .border_color(p.line)
            .child(icon("search", p.muted))
            .child(Input::new(&self.search).appearance(false).cleanable(true));
        let mut body = col().child(search).when(found.is_empty(), |b| {
            b.child(label("No matching Endpoint Bindings", p))
        });
        for (model, bindings) in found {
            let open = self.s.expanded.as_deref() == Some(model);
            let name = model.to_owned();
            let header = row()
                .min_h(px(42.))
                .child(icon(
                    if open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    p.muted,
                ))
                .child(title(name.clone()).text_size(px(16.)))
                .child(space())
                .child(tag(format!("{} bindings", bindings.len()), p.muted, p.key));
            let mut section =
                panel(p).child(click(format!("group-{name}"), header, cx, move |v, _| {
                    v.s.expanded = (!open).then(|| name.clone());
                    v.s.limit = 30
                }));
            if open {
                for b in bindings.iter().take(self.s.limit) {
                    let url = b.url();
                    let mut meta = row()
                        .flex_wrap()
                        .child(mono(format!("/e/{}/v1", b.binding_id)));
                    if !b.verified.is_empty() {
                        meta = meta.child(tag(
                            format!("Capability Canary · {}", b.verified.join(", ")),
                            p.green,
                            p.good,
                        ));
                    }
                    if b.policy_filtered {
                        meta = meta.child(tag("policy_filtered", p.amber, p.warn));
                    }
                    section = section.child(
                        col()
                            .border_t_1()
                            .border_color(p.line)
                            .pt(px(12.))
                            .child(
                                row()
                                    .child(format!(
                                        "{} · {} · {}",
                                        b.node_alias, b.target_id, b.collective_id
                                    ))
                                    .child(space())
                                    .child(
                                        button(
                                            format!("copy-{}", b.binding_id),
                                            "Copy URL",
                                            cx,
                                            move |v, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    url.clone(),
                                                ));
                                                v.s.message = "URL copied".into()
                                            },
                                        )
                                        .bg(p.key),
                                    ),
                            )
                            .child(meta),
                    );
                }
                if bindings.len() > self.s.limit {
                    section = section
                        .child(button("more", "Show more", cx, |v, _| v.s.limit += 30).bg(p.key));
                }
            }
            body = body.child(section);
        }
        body.child(title("Connected Harnesses (MCP & CLI)")).child(
            col()
                .bg(p.code)
                .border_1()
                .border_color(p.line)
                .rounded(px(16.))
                .px(px(16.))
                .py(px(14.))
                .child(mono("MCP    popcorn_availability {}"))
                .child(mono("CLI    popcorn opencode export")),
        )
    }
}
