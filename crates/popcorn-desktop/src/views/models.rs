use super::*;
impl Desktop {
    pub(super) fn models(&self, p: Palette, cx: &Cx) -> Div {
        let d = self.s.node();
        let cap = self.s.at_cap();
        let track = div()
            .relative()
            .h(px(10.))
            .rounded_full()
            .overflow_hidden()
            .bg(p.key)
            .child(
                div()
                    .absolute()
                    .rounded_full()
                    .h_full()
                    .w(relative(d.quota_gb as f32 / 120.))
                    .bg(p.selected),
            )
            .child(
                div()
                    .absolute()
                    .rounded_full()
                    .h_full()
                    .w(relative((d.pinned_gb / 120.).clamp(0., 1.)))
                    .bg(if cap { p.red } else { p.blue }),
            );
        let top = hero(p)
            .child(
                row()
                    .child(title("Model Storage Quota"))
                    .child(space())
                    .child(mono(format!("{} GB", d.quota_gb)).text_size(px(21.))),
            )
            .child(
                Slider::new(&self.slider)
                    .horizontal()
                    .bg(p.blue)
                    .text_color(p.blue)
                    .accessibility_label("Model Storage Quota"),
            )
            .child(track)
            .child(
                row()
                    .child(mono(format!(
                        "{:.1} GB {}",
                        d.pinned_gb,
                        if self.s.live {
                            "installed and reserved"
                        } else {
                            "pinned"
                        }
                    )))
                    .when(cap, |b| b.child(tag("At quota", p.red, p.danger)))
                    .child(space())
                    .child(mono("120 GB")),
            );
        let mut inbox = panel(p);
        for (i, r) in self.s.data.requests.iter().enumerate() {
            let id = r.id.clone();
            let full = r.full();
            let mut entry = row().child(r.model.clone()).child(space());
            if r.accepted {
                entry = entry.child(tag(
                    if self.s.live {
                        "Accepted"
                    } else {
                        "Sample claim"
                    },
                    p.green,
                    p.good,
                ));
            } else {
                if full {
                    entry = entry.child(tag(
                        format!("Already claimed ({}/{})", r.claims, r.desired),
                        p.amber,
                        p.warn,
                    ));
                }
                entry = entry.child(
                    button(
                        ("claim", i),
                        if full {
                            "Install anyway"
                        } else {
                            "Accept & Download"
                        },
                        cx,
                        move |v, _| v.send(Command::Accept(id.clone(), full)),
                    )
                    .bg(p.fill)
                    .text_color(rgb(0xffffff)),
                );
            }
            inbox = inbox.child(entry);
        }
        if self.s.data.requests.is_empty() {
            inbox = inbox.child(label("No open Model Requests", p));
        }
        let mut tabs = row().rounded_full().p(px(3.)).bg(p.key);
        for (i, name) in CATALOGS.into_iter().enumerate() {
            tabs = tabs.child(
                button(("catalog", i), name, cx, move |v, _| v.s.catalog = i)
                    .h(px(32.))
                    .flex_1()
                    .when(self.s.catalog == i, |b| b.bg(p.surface)),
            );
        }
        let mut catalog = panel(p).child(tabs);
        let target = self.s.data.targets.get(self.s.target);
        if !self.s.data.targets.is_empty() {
            let mut targets = row().flex_wrap();
            for (i, (_, name)) in self.s.data.targets.iter().enumerate() {
                targets = targets.child(
                    button(("target", i), name.clone(), cx, move |v, _| v.s.target = i).bg(
                        if self.s.target == i {
                            p.selected
                        } else {
                            p.key
                        },
                    ),
                );
            }
            catalog = catalog.child(targets);
        }
        if self.s.live && self.s.catalog != 0 {
            let index = self.s.catalog;
            catalog = catalog.child(
                row()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.catalog_inputs[index - 1])),
                    )
                    .child(
                        button(
                            "fetch",
                            if index == 1 {
                                "Search"
                            } else {
                                "Load manifest"
                            },
                            cx,
                            move |v, cx| {
                                let query = v.catalog_inputs[index - 1]
                                    .read(cx)
                                    .value()
                                    .trim()
                                    .to_owned();
                                if !query.is_empty() {
                                    v.send(Command::Catalog(index, query));
                                }
                            },
                        )
                        .bg(p.key),
                    ),
            );
        }
        let mut empty = true;
        for (i, m) in self
            .s
            .data
            .models
            .iter()
            .chain(self.s.extra.iter().flatten())
            .enumerate()
            .filter(|(_, m)| m.catalog == CATALOGS[self.s.catalog])
        {
            empty = false;
            let (fit, current) = target
                .and_then(|(id, _)| m.per_target.get(id))
                .map(|(f, p)| (f.as_str(), p.as_str()))
                .unwrap_or((&m.fit, &m.policy));
            let badge = match fit {
                "Great Fit" => tag("Great Fit", p.green, p.good),
                "Tight Fit" => tag("Tight Fit", p.amber, p.warn),
                "Won't Fit" => tag("Won't Fit", p.red, p.danger),
                _ => tag("Fit unknown", p.muted, p.key),
            };
            let mut entry = row()
                .flex_wrap()
                .child(m.name.clone())
                .child(badge)
                .child(space());
            if let (Some((id, _)), Some(descriptor)) = (target, &m.descriptor) {
                let target = id.clone();
                let model = descriptor.clone();
                entry = entry.child(
                    button(("install", i), "Install", cx, move |v, _| {
                        v.send(Command::Install(target.clone(), Box::new(model.clone())))
                    })
                    .bg(p.key),
                );
            }
            for policy in ["Pinned", "Allowed", "Blocked"] {
                let model = m.id.clone();
                let selected = target.map(|(id, _)| id.clone());
                entry = entry.child(
                    button(format!("policy-{i}-{policy}"), policy, cx, move |v, _| {
                        if v.s.live {
                            if let Some(id) = &selected {
                                v.send(Command::Policy(id.clone(), model.clone(), policy.into()));
                            }
                        } else {
                            v.s.data.models[i].policy = policy.into();
                        }
                    })
                    .h(px(32.))
                    .when(policy == current, |b| b.bg(p.selected).text_color(p.on_key)),
                );
            }
            catalog = catalog.child(entry);
        }
        if empty {
            catalog = catalog.child(label("No models from this catalog on the Node", p));
        }
        col()
            .child(top)
            .child(
                row().child(title("Model Requests")).child(space()).child(
                    button("request", "Request Model from Collective", cx, |v, _| {
                        v.s.sheet = Sheet::RequestModel
                    })
                    .bg(p.fill)
                    .text_color(rgb(0xffffff)),
                ),
            )
            .child(inbox)
            .child(title("Model Catalogs"))
            .child(label(
                format!(
                    "Compute Target policy · {}",
                    target.map_or(&d.target, |(_, t)| t)
                ),
                p,
            ))
            .child(catalog)
    }
}
