use super::*;
impl Desktop {
    pub(super) fn quota(&self, p: Palette) -> Div {
        let d = self.s.node();
        let cap = self.s.at_cap();
        let top = hero(p)
            .bg(self.motion.tint(Area::Storage, p.tonal, p))
            .child(
                row()
                    .child(title("Storage Limit"))
                    .child(space())
                    .child(mono(format!("{} GB", d.quota_gb)).text_size(px(21.))),
            )
            .child(
                Slider::new(&self.slider)
                    .horizontal()
                    .bg(p.blue)
                    .text_color(p.blue)
                    .accessibility_label("Storage Limit"),
            )
            .child(
                row()
                    .child(mono(format!(
                        "{} installed and reserved",
                        model_size(d.pinned_gb)
                    )))
                    .when(cap, |b| b.child(tag("Limit reached", p.red, p.danger)))
                    .child(space())
                    .child(mono(format!("{MAX_QUOTA_GB} GB"))),
            );
        top.child(label("Lower limits keep existing files.", p))
    }
    pub(super) fn target_picker(&self, p: Palette, cx: &Cx) -> Div {
        let targets = &self.s.data.targets;
        if targets.is_empty() {
            return label("Enable a GPU to download models.", p);
        }
        row()
            .flex_wrap()
            .child("GPU")
            .children(targets.iter().enumerate().map(|(i, t)| {
                let active = i == self.s.target;
                let color = if active { p.on_key } else { p.ink };
                click(
                    ("target", i),
                    row()
                        .rounded_full()
                        .px(px(12.))
                        .py(px(7.))
                        .gap(px(6.))
                        .text_size(px(13.))
                        .bg(if active { p.selected } else { p.subcard })
                        .text_color(color)
                        .child(hardware_glyph(
                            &format!("{} {} {}", t.vendor, t.backend, t.label),
                            px(16.),
                            color,
                        ))
                        .child(format!("{} · {:.0} GB", t.label, t.vram_gb)),
                    cx,
                    move |v, _| v.s.target = i,
                )
            }))
            .when(self.s.target_id().ends_with("-combined"), |r| {
                r.child(tag("Splits large models across all GPUs", p.muted, p.key))
            })
    }
    pub(super) fn load_catalog(&mut self, index: usize, value: String) {
        let value = value.trim().to_owned();
        if value.is_empty() {
            self.s.message = if index == 1 {
                "Enter a model name."
            } else {
                "Enter a path or manifest URL."
            }
            .into();
            return;
        }
        if index == 2
            && !value.starts_with("https://")
            && !value.starts_with("http://")
            && value.to_ascii_lowercase().ends_with(".gguf")
        {
            if self.s.target_id().is_empty() {
                self.s.message = "Enable a GPU first.".into();
                return;
            }
            self.send(Command::ImportLocal(self.s.target_id().into(), value));
        } else {
            if index == 1 {
                self.s.hf_query = value.clone();
                if self.s.sheet == Sheet::RequestModel && !self.s.searching {
                    self.selection = None;
                    self.fill_catalog[0] = Some(value.clone());
                }
            }
            let sort = self.s.model_sort.api_key().to_owned();
            self.send(Command::Catalog(index, value, sort));
        }
    }
    fn browse(&self, cx: &mut Cx) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose model or manifest".into()),
        });
        cx.spawn(async move |view, cx| {
            if let Ok(Ok(Some(paths))) = prompt.await
                && let Some(path) = paths.first()
            {
                let _ = view.update(cx, |v, cx| {
                    v.fill_catalog[1] = Some(path.to_string_lossy().into_owned());
                    cx.notify();
                });
            }
        })
        .detach();
    }
    pub(super) fn sort_bar(&self, id: &'static str, remote: bool, p: Palette, cx: &Cx) -> Div {
        let options: &[ModelSort] = if remote {
            &ModelSort::ALL
        } else {
            &ModelSort::LOCAL
        };
        row()
            .flex_wrap()
            .gap(px(4.))
            .child(label("Sort by", p))
            .children(options.iter().copied().enumerate().map(|(i, sort)| {
                chip(
                    (id, i),
                    sort.label(),
                    self.s.model_sort == sort,
                    p,
                    cx,
                    move |v, cx| {
                        v.s.model_sort = sort;
                        if remote && sort.is_remote() && !v.s.searching {
                            let typed = if v.s.sheet == Sheet::RequestModel {
                                v.request.read(cx).value().trim().to_owned()
                            } else {
                                v.catalog_inputs[0].read(cx).value().trim().to_owned()
                            };
                            let q = if !typed.is_empty() {
                                typed
                            } else {
                                v.s.hf_query.clone()
                            };
                            if !q.is_empty() {
                                v.load_catalog(1, q);
                            }
                        }
                    },
                )
            }))
    }
    pub(super) fn model_list(&self, index: usize, p: Palette, cx: &Cx) -> Div {
        let target = self
            .s
            .data
            .targets
            .get(self.s.target)
            .map(|t| t.id.clone())
            .unwrap_or_default();
        let mut entries: Vec<_> = if index == 0 {
            self.s
                .data
                .models
                .iter()
                .filter(|m| m.catalog == "Starter")
                .collect()
        } else {
            self.s.extra[index - 1].iter().collect()
        };
        let sort = if index == 0
            && self.s.model_sort.is_remote()
            && self.s.model_sort != ModelSort::Official
        {
            ModelSort::FitsBest
        } else {
            self.s.model_sort
        };
        sort_models(&mut entries, sort, &target);
        let mut list = col();
        for (i, m) in entries.into_iter().enumerate() {
            let large = fit(m, &target) == "Won't Fit";
            let badge = if self.s.onboarding_active && i == 0 && fit(m, &target) == "Great Fit" {
                tag("Recommended · Runs great", p.green, p.good)
            } else {
                fit_badge(m, &target, p)
            };
            let installed = self
                .s
                .data
                .installed
                .iter()
                .any(|x| x.target_id == target && x.matches(m));
            let context = if m.context_length == 0 {
                String::new()
            } else {
                format!(" · {} token context", m.context_length)
            };
            let repo = if m.repo.is_empty() {
                String::new()
            } else {
                format!("{} · ", m.repo)
            };
            let mut entry = row()
                .flex_wrap()
                .when(i > 0, |r| r.border_t_1().border_color(p.line).pt(px(12.)))
                .child(
                    col()
                        .flex_1()
                        .min_w(px(210.))
                        .gap(px(4.))
                        .child(
                            row()
                                .flex_wrap()
                                .child(
                                    div()
                                        .truncate()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(friendly(&m.name, "Catalog model")),
                                )
                                .when_some(trust_badge(m, p), |r, b| r.child(b))
                                .child(badge),
                        )
                        .child(label(
                            format!("{repo}{}{context} · {}", model_size(m.size_gb), m.workload),
                            p,
                        )),
                );
            if !self.s.onboarding_active {
                let selected = m.clone();
                let request = button(("request-row", i), "Request", cx, move |v, _| {
                    v.open_request(Some(selected.clone()))
                });
                entry = entry.child(if large {
                    request.bg(p.fill).text_color(rgb(0xffffff))
                } else {
                    request.bg(p.subcard).text_color(p.blue)
                });
            }
            entry = if installed {
                entry.child(tag("Installed", p.green, p.good))
            } else if self.s.downloading.contains(&(target.clone(), m.id.clone())) {
                entry.child(tag("Downloading…", p.on_key, p.selected))
            } else if large {
                entry
            } else if let Some(desc) = m.descriptor.clone().filter(|_| !target.is_empty()) {
                let t = target.clone();
                entry.child(primary(("download", i), "Download", p, cx, move |v, _| {
                    v.send(Command::Install(t.clone(), Box::new(desc.clone())))
                }))
            } else {
                entry.child(tag("Unavailable", p.muted, p.key))
            };
            list = list.child(entry)
        }
        list
    }
    fn installed(&self, p: Palette, cx: &Cx) -> Div {
        let mut list = self.motion.card(Area::Installed, p);
        if self.s.data.installed.is_empty() {
            return list.child(label("Choose a starter model below.", p));
        }
        for (i, m) in self.s.data.installed.iter().enumerate() {
            let (target, id) = (m.target_id.clone(), m.model_id.clone());
            let choices = row().gap(px(3.)).children(
                ["Pinned", "Allowed", "Blocked"]
                    .into_iter()
                    .enumerate()
                    .map(|(j, name)| {
                        let (target, id) = (target.clone(), id.clone());
                        chip(
                            ("policy", 3 * i + j),
                            ["Keep", "Auto", "Off"][j],
                            m.policy == name,
                            p,
                            cx,
                            move |v, _| {
                                v.send(Command::Policy(target.clone(), id.clone(), name.into()))
                            },
                        )
                    }),
            );
            let ctx_choices = if m.is_chat {
                Some(
                    row()
                        .flex_wrap()
                        .gap(px(4.))
                        .child(label("Context", p))
                        .children(
                            [
                                (16384u32, "16K"),
                                (32768, "32K"),
                                (65536, "64K"),
                                (131072, "128K"),
                                (200000, "200K"),
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(j, (tokens, label_txt))| {
                                let (target, id) = (target.clone(), id.clone());
                                chip(
                                    ("ctx", 5 * i + j),
                                    label_txt,
                                    m.context_length == tokens,
                                    p,
                                    cx,
                                    move |v, _| {
                                        v.send(Command::SetModelContext(
                                            target.clone(),
                                            id.clone(),
                                            tokens,
                                        ))
                                    },
                                )
                            }),
                        ),
                )
            } else {
                None
            };
            let ctx_label = if m.context_length >= 1000 {
                format!(" · {}K ctx", m.context_length / 1000)
            } else {
                String::new()
            };
            list = list.child(
                col()
                    .gap(px(8.))
                    .when(i > 0, |r| r.border_t_1().border_color(p.line).pt(px(12.)))
                    .child(
                        row()
                            .flex_wrap()
                            .child(
                                col()
                                    .flex_1()
                                    .min_w(px(140.))
                                    .gap(px(3.))
                                    .child(friendly(&m.name, "Local model"))
                                    .child(label(
                                        format!(
                                            "{} · {}{} · {}{}",
                                            model_size(m.size_gb),
                                            m.quantization,
                                            ctx_label,
                                            friendly(&m.target_label, "GPU"),
                                            if m.pinned { " · Kept on disk" } else { "" }
                                        ),
                                        p,
                                    )),
                            )
                            .child(choices)
                            .when_some(
                                self.s.data.bindings.iter().find(|b| {
                                    b.local
                                        && b.target_id == target
                                        && (b.model_id == id
                                            || (!m.sha256.is_empty() && b.model_sha256 == m.sha256))
                                        && b.is_chat()
                                }),
                                |r, b| r.child(self.chat_test(b, p, cx)),
                            )
                            .child(
                                if self.s.removing.as_ref() == Some(&(target.clone(), id.clone())) {
                                    row()
                                        .flex_wrap()
                                        .child(format!("Delete {}?", model_size(m.size_gb)))
                                        .child(
                                            button(("delete", i), "Delete", cx, move |v, _| {
                                                v.s.removing = None;
                                                v.send(Command::RemoveModel(
                                                    target.clone(),
                                                    id.clone(),
                                                ))
                                            })
                                            .bg(p.stop)
                                            .text_color(rgb(0xffffff)),
                                        )
                                        .child(
                                            button(("cancel-delete", i), "Cancel", cx, |v, _| {
                                                v.s.removing = None
                                            })
                                            .bg(p.subcard),
                                        )
                                } else {
                                    row().child(
                                        button(("remove", i), "Remove", cx, move |v, _| {
                                            v.s.removing = Some((target.clone(), id.clone()))
                                        })
                                        .text_color(p.red)
                                        .bg(p.danger),
                                    )
                                },
                            ),
                    )
                    .when_some(ctx_choices, |c, row_div| c.child(row_div)),
            )
        }
        list
    }
    fn requests(&self, p: Palette, cx: &Cx) -> Div {
        let mut list = self.motion.card(Area::Requests, p);
        if self.s.data.requests.is_empty() {
            return list.child(label("No open requests.", p));
        }
        for (i, r) in self.s.data.requests.iter().enumerate() {
            let id = r.id.clone();
            let full = r.full();
            let group = self
                .s
                .data
                .collectives
                .iter()
                .find(|g| g.id == r.collective_id)
                .or_else(|| {
                    (self.s.data.collectives.len() == 1).then(|| &self.s.data.collectives[0])
                });
            let candidate = r.candidates.first();
            let req_size_gb = candidate
                .map(|c| c.size_bytes as f32 / 1e9)
                .or_else(|| {
                    self.s
                        .data
                        .models
                        .iter()
                        .find(|m| m.id == r.model || m.name == r.model)
                        .map(|m| m.size_gb)
                })
                .unwrap_or(0.);
            let req_model = self
                .s
                .data
                .models
                .iter()
                .find(|m| m.id == r.model || m.name == r.model);
            let mut entry = row().flex_wrap().child(
                col()
                    .gap(px(3.))
                    .flex_1()
                    .child(friendly(&r.model, "Requested model"))
                    .child(
                        row()
                            .flex_wrap()
                            .gap(px(6.))
                            .child(label(
                                format!("{} of {} computers ready", r.claims, r.desired),
                                p,
                            ))
                            .when_some(
                                self.nodes_badge(req_size_gb, req_model, group, p),
                                |r, b| r.child(b),
                            ),
                    ),
            );
            let key = candidate.map_or_else(
                || (String::new(), r.id.clone()),
                |c| (self.s.target_id().to_owned(), c.id.clone()),
            );
            if let Some(g) = group {
                entry = entry.child(label(g.name.clone(), p));
            }
            if let Some(c) = candidate {
                let raw = crate::catalog::model(
                    &serde_json::json!(c),
                    &serde_json::Value::Null,
                    &self.s.data.targets,
                );
                let m = self
                    .s
                    .data
                    .models
                    .iter()
                    .chain(self.s.extra.iter().flatten())
                    .find(|m| m.id == c.id || (!c.sha256.is_empty() && m.sha256 == c.sha256))
                    .unwrap_or(&raw);
                entry = entry.child(mono(model_size(raw.size_gb))).child(fit_badge(
                    m,
                    self.s.target_id(),
                    p,
                ));
            }
            if !r.accepted {
                let cancel = id.clone();
                entry = entry.child(
                    button(("cancel-request", i), "Cancel", cx, move |v, _| {
                        v.send(Command::CancelRequest(cancel.clone()))
                    })
                    .bg(p.subcard),
                );
            }
            entry = if self.s.downloading.contains(&key) {
                entry.child(tag("Downloading…", p.on_key, p.selected))
            } else if r.accepted {
                entry.child(tag("Accepted", p.green, p.good))
            } else {
                let cmd = Command::Accept(id, full);
                entry.child(
                    button(
                        ("accept", i),
                        if full {
                            "Install anyway"
                        } else {
                            "Accept & download"
                        },
                        cx,
                        move |v, _| v.send(cmd.clone()),
                    )
                    .bg(p.key),
                )
            };
            list = list.child(entry)
        }
        list
    }
    pub(super) fn models(&self, p: Palette, cx: &Cx) -> Div {
        let index = self.s.catalog;
        let mut add =
            self.motion
                .card(Area::Models, p)
                .child(row().gap(px(6.)).flex_wrap().children(
                    CATALOGS.into_iter().enumerate().map(|(i, name)| {
                        chip(("catalog", i), name, index == i, p, cx, move |v, _| {
                            v.s.catalog = i
                        })
                    }),
                ));
        if index > 0 {
            add = add.child(
                row()
                    .flex_wrap()
                    .child(
                        div()
                            .min_w(px(140.))
                            .flex_1()
                            .child(Input::new(&self.catalog_inputs[index - 1])),
                    )
                    .when(index == 2, |r| {
                        r.child(
                            button("browse-file", "Browse…", cx, |v, cx| v.browse(cx))
                                .bg(p.subcard),
                        )
                    })
                    .child(
                        button(
                            "load",
                            if index == 1 { "Search" } else { "Import" },
                            cx,
                            move |v, cx| {
                                v.load_catalog(
                                    index,
                                    v.catalog_inputs[index - 1].read(cx).value().to_string(),
                                )
                            },
                        )
                        .bg(p.selected)
                        .text_color(p.on_key),
                    ),
            );
            if index == 1 {
                add = add
                    .child(
                        row().flex_wrap().children(
                            ["Qwen", "Llama", "Gemma", "DeepSeek"]
                                .into_iter()
                                .enumerate()
                                .map(|(i, q)| {
                                    chip(("quick-search", i), q, false, p, cx, move |v, _| {
                                        if !v.s.searching {
                                            v.fill_catalog[0] = Some(q.into());
                                            v.load_catalog(1, q.into());
                                        }
                                    })
                                }),
                        ),
                    )
                    .child(self.sort_bar("hf-sort", true, p, cx));
                if self.s.searching {
                    add = add.child(label("Searching…", p));
                } else if self.s.searched && self.s.extra[0].is_empty() {
                    add = add.child(label("No models found", p));
                }
            } else if self.s.importing {
                add = add.child(label("Importing…", p));
            }
        } else {
            add = add.child(self.sort_bar("starter-sort", false, p, cx));
        }
        col()
            .child(self.quota(p))
            .child(title("Installed on This Computer"))
            .child(self.installed(p, cx))
            .child(self.target_picker(p, cx))
            .child(
                row()
                    .flex_wrap()
                    .child(title("Collective Model Requests"))
                    .child(space())
                    .child(
                        button("open-request", "+ Request Model", cx, |v, _| {
                            v.open_request(None)
                        })
                        .bg(p.key),
                    ),
            )
            .child(self.requests(p, cx))
            .child(title("Add Models"))
            .child(add.child(self.model_list(index, p, cx)))
    }
    pub(super) fn supported_nodes(
        &self,
        size_gb: f32,
        model: Option<&Model>,
        collective: Option<&Collective>,
    ) -> Vec<String> {
        let mut nodes = Vec::new();
        let local_fits = if let Some(m) = model {
            self.s
                .data
                .targets
                .iter()
                .any(|t| matches!(fit(m, &t.id), "Great Fit" | "Tight Fit"))
        } else if size_gb > 0. {
            self.s
                .data
                .targets
                .iter()
                .any(|t| (t.vram_gb - t.reserve_gb).max(0.) >= size_gb * 1.15)
        } else {
            false
        };
        if local_fits {
            nodes.push(friendly(&self.s.node().name, "This computer"));
        }
        if let Some(g) = collective {
            let mut by_peer = std::collections::BTreeMap::<String, f32>::new();
            for peer in &g.peers {
                let entry = by_peer.entry(peer.node_alias.clone()).or_insert(0.);
                *entry = entry.max(peer.available_vram_gb);
            }
            for (alias, avail) in by_peer {
                if avail > 0. && size_gb > 0. && size_gb * 1.15 <= avail && !nodes.contains(&alias)
                {
                    nodes.push(alias);
                }
            }
        }
        nodes
    }
    pub(super) fn nodes_badge(
        &self,
        size_gb: f32,
        model: Option<&Model>,
        collective: Option<&Collective>,
        p: Palette,
    ) -> Option<Div> {
        if size_gb <= 0. && model.is_none() {
            return None;
        }
        let nodes = self.supported_nodes(size_gb, model, collective);
        Some(if nodes.is_empty() {
            tag("Too large for connected nodes", p.red, p.danger)
        } else {
            tag(format!("Runs on: {}", nodes.join(", ")), p.green, p.good)
        })
    }
}
fn fit<'a>(m: &'a Model, target: &str) -> &'a str {
    m.per_target.get(target).map_or(&m.fit, |t| &t.0)
}

pub(super) fn model_size(gb: f32) -> String {
    if gb < 1. {
        format!("{:.0} MB", gb * 1000.)
    } else {
        format!("{gb:.1} GB")
    }
}
pub(super) fn trust_badge(m: &Model, p: Palette) -> Option<Div> {
    match m.trust.as_str() {
        "Official" => Some(tag("Official", p.green, p.good)),
        "Trusted" => Some(tag("Trusted", p.on_key, p.selected)),
        _ => None,
    }
}

pub(super) fn sort_models(entries: &mut Vec<&Model>, sort: ModelSort, target: &str) {
    match sort {
        ModelSort::Official => entries.sort_by_key(|m| match m.trust.as_str() {
            "Official" => 0u8,
            "Trusted" => 1,
            _ => 2,
        }),
        ModelSort::FitsBest => entries.sort_by_key(|m| match fit(m, target) {
            "Great Fit" => 0u8,
            "Tight Fit" => 1,
            "Won't Fit" => 3,
            _ => 2,
        }),
        ModelSort::Smallest => entries.sort_by(|a, b| a.size_gb.total_cmp(&b.size_gb)),
        ModelSort::Downloads | ModelSort::Likes | ModelSort::Newest => {}
    }
}

pub(super) fn matches_query(m: &Model, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = format!("{} {} {}", m.name, m.id, m.repo).to_lowercase();
    q.split(|c: char| c.is_whitespace() || matches!(c, '-' | '_' | '/' | '.'))
        .filter(|tok| !tok.is_empty())
        .all(|tok| hay.contains(tok))
}

pub(super) fn fit_badge(m: &Model, target: &str, p: Palette) -> Div {
    match fit(m, target) {
        "Great Fit" => tag("Runs great", p.green, p.good),
        "Tight Fit" => tag("Tight fit", p.amber, p.warn),
        "Won't Fit" => tag("Too large", p.red, p.danger),
        _ => tag("Fit unknown", p.muted, p.key),
    }
}

#[cfg(test)]
mod tests {
    use super::{matches_query, model_size, sort_models};
    use crate::state::{Model, ModelSort};
    #[test]
    fn model_size_keeps_small_models_readable() {
        assert_eq!(model_size(0.398), "398 MB");
        assert_eq!(model_size(4.9), "4.9 GB");
    }
    #[test]
    fn multi_word_query_matches_hyphenated_hf_models() {
        let m = Model {
            id: "google/gemma-4-12B-it-qat-q4_0-gguf/gemma-4-12b-it-qat-q4_0.gguf".into(),
            name: "gemma-4-12b-it-qat-q4_0".into(),
            repo: "google/gemma-4-12B-it-qat-q4_0-gguf".into(),
            trust: "Official".into(),
            size_gb: 7.4,
            ..Default::default()
        };
        assert!(matches_query(&m, "gemma 4"));
        assert!(matches_query(&m, "google gemma 4 12b"));
        assert!(!matches_query(&m, "qwen 3"));
    }
    #[test]
    fn official_sort_ranks_official_then_trusted_then_community() {
        let a = Model {
            name: "community".into(),
            trust: "".into(),
            ..Default::default()
        };
        let b = Model {
            name: "trusted".into(),
            trust: "Trusted".into(),
            ..Default::default()
        };
        let c = Model {
            name: "official".into(),
            trust: "Official".into(),
            ..Default::default()
        };
        let mut list = vec![&a, &b, &c];
        sort_models(&mut list, ModelSort::Official, "");
        assert_eq!(
            list.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
            vec!["official", "trusted", "community"]
        );
    }
}
