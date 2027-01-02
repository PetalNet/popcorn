mod brand;
use crate::services::{self, DesktopPrefs, UpdateState};
use brand::{hardware_glyph, hardware_tile};
use motion::ToastKind;
use motion::{Area, Motion};
mod endpoints;
mod home;
mod models;
mod motion;
mod onboarding;
mod settings;
mod sheets;
mod usage;

use crate::{
    client::{Event, Sender},
    state::*,
    theme::PopcornPalette as Palette,
};
use gpui_kit::{
    component::{
        Theme, ThemeMode,
        input::{Input, InputEvent, InputState},
        slider::{Slider, SliderEvent, SliderState},
    },
    prelude::FluentBuilder,
    *,
};
type Cx<'a> = Context<'a, Desktop>;
const MONO: &str = "JetBrains Mono";
fn row() -> Div {
    div().flex().items_center().gap(px(12.))
}
fn col() -> Div {
    div().flex().flex_col().gap(px(12.)).flex_shrink_0()
}
fn space() -> Div {
    div().flex_1()
}
fn title(s: impl Into<SharedString>) -> Div {
    div()
        .font_weight(FontWeight::BOLD)
        .text_size(px(19.))
        .child(s.into())
}
fn mono(s: impl Into<SharedString>) -> Div {
    div().font_family(MONO).text_size(px(12.5)).child(s.into())
}
gpui_kit::assets::icon_assets!(
    RailIcons,
    [
        House,
        ChartColumn,
        Boxes,
        Sun,
        Moon,
        Settings,
        Network,
        Search,
        ChevronDown,
        ChevronRight
    ]
);
fn icon(name: &str, color: Rgba) -> Svg {
    let path = format!("icons/{name}.svg");
    match RailIcons.load(&path) {
        Ok(Some(bytes)) => svg().data(&bytes),
        _ => svg().path(path),
    }
    .size(px(20.))
    .text_color(color)
}
fn tag(s: impl Into<SharedString>, fg: Rgba, bg: Rgba) -> Div {
    div()
        .rounded_full()
        .px(px(10.))
        .py(px(3.))
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .bg(bg)
        .whitespace_nowrap()
        .child(s.into())
}
fn panel(p: Palette) -> Div {
    col().bg(p.panel).rounded(px(16.)).px(px(20.)).py(px(18.))
}
fn hero(p: Palette) -> Div {
    col()
        .bg(p.tonal)
        .rounded(px(20.))
        .px(px(24.))
        .py(px(22.))
        .gap(px(16.))
}
fn label(s: impl Into<SharedString>, p: Palette) -> Div {
    div()
        .text_size(px(12.5))
        .text_color(p.muted)
        .child(s.into())
}
fn metric(s: &str, value: impl Into<SharedString>, p: Palette) -> Div {
    col()
        .gap(px(4.))
        .flex_1()
        .child(label(s.to_owned(), p))
        .child(mono(value).text_size(px(21.)).font_weight(FontWeight::BOLD))
}
fn click(
    id: impl Into<ElementId>,
    base: Div,
    cx: &Cx,
    action: impl Fn(&mut Desktop, &mut Cx) + 'static,
) -> Stateful<Div> {
    base.id(id)
        .focusable()
        .tab_stop(true)
        .focus_visible(|s| s.border_2().border_color(rgb(0x0a62e8)))
        .cursor_pointer()
        .hover(|s| s.opacity(0.78))
        .on_click(cx.listener(move |v, _, _, cx| {
            v.s.message.clear();
            action(v, cx);
            if !v.s.message.is_empty() {
                v.motion.feedback(v.s.message.clone());
            }
            cx.notify()
        }))
}
fn button(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    cx: &Cx,
    action: impl Fn(&mut Desktop, &mut Cx) + 'static,
) -> Stateful<Div> {
    click(
        id,
        row()
            .justify_center()
            .h(px(38.))
            .px(px(15.))
            .rounded_full()
            .text_size(px(13.5))
            .font_weight(FontWeight::SEMIBOLD)
            .whitespace_nowrap()
            .child(text.into()),
        cx,
        action,
    )
}

fn primary(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    p: Palette,
    cx: &Cx,
    action: impl Fn(&mut Desktop, &mut Cx) + 'static,
) -> Stateful<Div> {
    button(id, text, cx, action)
        .bg(p.fill)
        .text_color(rgb(0xffffff))
}
fn chip(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    active: bool,
    p: Palette,
    cx: &Cx,
    action: impl Fn(&mut Desktop, &mut Cx) + 'static,
) -> Stateful<Div> {
    button(id, text, cx, action)
        .h(px(32.))
        .px(px(11.))
        .text_size(px(13.))
        .bg(if active { p.selected } else { p.key })
        .text_color(if active { p.on_key } else { p.ink })
}
fn separator(p: Palette) -> Div {
    div().h(px(1.)).bg(p.line).flex_shrink_0()
}
fn copy(cx: &mut Cx, text: String) {
    cx.write_to_clipboard(ClipboardItem::new_string(text))
}
pub struct Desktop {
    motion: Motion,
    dialog_focus: FocusHandle,
    selection: Option<Model>,
    fill_request: Option<String>,
    fill_group: Option<String>,
    fill_catalog: [Option<String>; 2],
    clipboard_ticket: Option<String>,
    prefs: DesktopPrefs,
    silent_check: bool,
    alias: Entity<InputState>,
    ticket: Entity<InputState>,
    fill_alias: Option<String>,
    paste: Option<String>,
    focus_name: bool,
    created: Option<String>,
    s: State,
    tx: Sender,
    search: Entity<InputState>,
    request: Entity<InputState>,
    catalog_inputs: [Entity<InputState>; 2],
    hours: Entity<InputState>,
    collective_name: Entity<InputState>,
    slider: Entity<SliderState>,
    dragging: bool,
}
impl Desktop {
    pub fn new(tx: Sender, w: &mut Window, cx: &mut Cx) -> Self {
        let _ = tx.send(Command::DetectTools);
        let search = cx.new(|cx| InputState::new(w, cx).placeholder("Search models or computers"));
        let request = cx.new(|cx| InputState::new(w, cx).placeholder("Catalog model name or ID"));
        cx.subscribe(&search, |v, _, _: &InputEvent, cx| {
            v.s.expanded = None;
            v.s.limit = 30;
            cx.notify()
        })
        .detach();
        let slider = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(MAX_QUOTA_GB as f32)
                .step(1.)
                .default_value(80.)
        });
        cx.subscribe(&slider, |v, _, e: &SliderEvent, cx| {
            let (SliderEvent::Change(value) | SliderEvent::Release(value)) = e;
            let gb = value.start().round() as u32;
            v.dragging = matches!(e, SliderEvent::Change(_));
            v.s.data.devices[v.s.selected].quota_gb = gb;
            if !v.dragging {
                v.send(Command::Quota(gb));
            }
            cx.notify()
        })
        .detach();
        let prefs = services::data_dir()
            .map(|d| DesktopPrefs::load(&d))
            .unwrap_or_default();
        let dark = prefs.dark_mode.unwrap_or_else(|| {
            matches!(
                w.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            )
        });
        Theme::change(
            if dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            Some(w),
            cx,
        );
        let view = Self {
            motion: Motion::default(),
            dialog_focus: cx.focus_handle(),
            selection: None,
            fill_request: None,
            fill_group: None,
            fill_catalog: [None, None],
            clipboard_ticket: None,
            prefs,
            silent_check: true,
            s: State {
                dark,
                limit: 30,
                message: "Connecting…".into(),
                ..Default::default()
            },
            alias: cx.new(|cx| InputState::new(w, cx).placeholder("Computer name")),
            ticket: cx.new(|cx| {
                InputState::new(w, cx)
                    .masked(true)
                    .placeholder("Paste an Invite Ticket")
            }),
            fill_alias: None,
            paste: None,
            focus_name: false,
            created: None,
            tx,
            search,
            request,
            catalog_inputs: [
                "Search Hugging Face GGUF",
                "GGUF file or manifest path / URL",
            ]
            .map(|hint| cx.new(|cx| InputState::new(w, cx).placeholder(hint))),
            collective_name: cx
                .new(|cx| InputState::new(w, cx).placeholder("e.g. Family or Home Lab")),
            hours: cx.new(|cx| InputState::new(w, cx).placeholder("23:00–07:00")),
            slider,
            dragging: false,
        };
        for (i, input) in [
            &view.ticket,
            &view.alias,
            &view.hours,
            &view.collective_name,
            &view.request,
            &view.catalog_inputs[0],
            &view.catalog_inputs[1],
        ]
        .into_iter()
        .enumerate()
        {
            cx.subscribe(input, move |v, _, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    if i == 4
                        && v.selection
                            .as_ref()
                            .is_some_and(|m| m.name != v.request.read(cx).value().as_ref())
                    {
                        v.selection = None;
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { .. } if v.s.live => {
                    v.s.message.clear();
                    match i {
                        0 => v.join(cx),
                        1 => {
                            if v.save_name(cx) {
                                v.s.renaming = false;
                                if v.s.onboarding_active && v.s.onboarding_step == 0 {
                                    v.go_to_step(1);
                                }
                            }
                        }
                        2 => v.apply_hours(cx),
                        3 => v.create(cx),
                        4 => {
                            v.selection = None;
                            v.load_catalog(1, v.request.read(cx).value().to_string());
                        }
                        _ => v.load_catalog(
                            i - 4,
                            v.catalog_inputs[i - 5].read(cx).value().to_string(),
                        ),
                    }
                    if !v.s.message.is_empty() {
                        v.motion.feedback(v.s.message.clone());
                    }
                    cx.notify();
                }
                _ => {}
            })
            .detach();
        }
        view
    }
    fn theme(&mut self, cx: &mut Cx) {
        self.s.toggle();
        self.prefs.dark_mode = Some(self.s.dark);
        self.motion.flash(Area::Appearance);
        self.save_prefs(if self.s.dark {
            "Dark mode"
        } else {
            "Light mode"
        });
        Theme::change(
            if self.s.dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            None,
            cx,
        );
    }

    fn send(&mut self, c: Command) {
        let c = self.s.resolve_accept(c);
        if let Some(id) = c.download_id()
            && !self.s.downloading.insert(id)
        {
            return;
        }
        match &c {
            Command::Invite(..) | Command::PairPhone(..) => self.s.invite_loading = true,
            Command::JoinCollective(_) | Command::Create(_) => {
                if self.s.group_busy {
                    return;
                }
                self.s.group_busy = true;
            }
            Command::Catalog(1, _, _) => {
                if self.s.searching {
                    return;
                }
                self.s.searching = true;
                self.s.extra[0].clear();
                self.s.searched = false;
            }
            Command::Catalog(2, _, _) | Command::ImportLocal(..) => {
                if self.s.importing {
                    return;
                }
                self.s.importing = true;
            }
            _ => {}
        }
        let area = match &c {
            Command::CheckUpdate { silent } => {
                self.silent_check = *silent;
                self.s.update = UpdateState::Checking;
                Area::Updates
            }
            Command::InstallUpdate(..) => {
                self.s.update = UpdateState::Downloading;
                Area::Updates
            }
            Command::TestEndpoint(id) => {
                self.s.tests.insert(id.clone(), None);
                Area::Endpoint
            }
            Command::RenameNode(_) => Area::Name,
            Command::Control(..)
            | Command::SetProfile(_)
            | Command::ClearQuiet
            | Command::Quiet(..)
            | Command::Workdays => Area::Sharing,
            Command::ConnectTool(_) | Command::SyncOpenCode | Command::CopyToken => Area::Tools,
            Command::Invite(..)
            | Command::Create(..)
            | Command::JoinCollective(..)
            | Command::Confirm(..) => Area::Collective,
            Command::Quota(_) => Area::Storage,
            Command::Install(..) | Command::ImportLocal(..) | Command::Catalog(..) => Area::Models,
            Command::Policy(..) | Command::SetModelContext(..) | Command::RemoveModel(..) => {
                Area::Installed
            }
            Command::CancelRequest(_)
            | Command::Accept(..)
            | Command::AcceptTarget { .. }
            | Command::Propose(..)
            | Command::Request(..) => Area::Requests,
            _ => Area::General,
        };
        if !matches!(
            c,
            Command::Refresh
                | Command::DetectTools
                | Command::Catalog(..)
                | Command::TestEndpoint(_)
                | Command::CopyToken
                | Command::CheckUpdate { .. }
                | Command::Invite(..)
        ) {
            self.motion.trigger_pop();
            self.motion.flash(area);
        }
        self.s.message.clear();
        if let Err(err) = self.tx.send(c) {
            if let Some(id) = err.0.download_id() {
                self.s.downloading.remove(&id);
            }
            self.s.message = "Computer offline".into()
        }
    }
    fn settings(&mut self) {
        let _ = self.tx.send(Command::DetectTools);
        self.fill_alias = Some(self.s.node().name.clone());
        self.focus_name = false;
        self.s.renaming = false;
        self.s.navigate(Page::Settings);
        self.s.message.clear()
    }
    fn save_setup(&mut self, step: Option<usize>, paused: bool) {
        self.prefs.onboarding_step = step;
        self.prefs.onboarding_paused = paused;
        self.save_prefs("");
    }
    fn go_to_step(&mut self, step: usize) {
        self.s.advance_after_group = false;
        self.s.onboarding_step = step;
        self.save_setup(Some(step), false);
    }
    fn pause_setup(&mut self) {
        self.save_setup(Some(self.s.onboarding_step), true);
        self.s.advance_after_group = false;
        self.s.onboarding_active = false;
        self.s.qr = None;
        self.s.navigate(Page::Home);
    }
    fn complete_setup(&mut self, pair_phone: bool) {
        self.save_setup(None, false);
        self.send(Command::CompleteOnboarding { pair_phone });
    }
    fn setup(&mut self, step: usize) {
        let _ = self.tx.send(Command::DetectTools);
        self.fill_alias = Some(self.s.node().name.clone());
        self.s.onboarding_active = true;
        self.go_to_step(step);
        self.s.onboarding_collective_tab = 0;
        self.s.qr = None;
        self.s.sheet = Sheet::None;
    }
    pub fn receive(&mut self, e: Event, cx: &mut Cx) {
        let mut kind = ToastKind::Success;
        let announce = !matches!(
            &e,
            Event::Live(_) | Event::Offline | Event::Tools(_) | Event::UpdateState(_)
        );
        match e {
            Event::Live(mut data) => {
                let first_snapshot = !self.s.onboarding_auto_checked;
                if self.s.check_setup(&data, &self.prefs) {
                    self.fill_alias = Some(data.devices[0].name.clone());
                }
                if data.onboarding_completed {
                    if self.prefs.onboarding_step.is_some() || self.prefs.onboarding_paused {
                        self.save_setup(None, false);
                    }
                } else if first_snapshot
                    && self.prefs.onboarding_step != Some(self.s.onboarding_step)
                {
                    self.save_setup(Some(self.s.onboarding_step), self.prefs.onboarding_paused);
                }
                if self.dragging && self.s.live {
                    data.devices[0].quota_gb = self.s.node().quota_gb;
                }
                self.s.selected = 0;
                self.s.target = self
                    .s
                    .data
                    .targets
                    .get(self.s.target)
                    .and_then(|old| data.targets.iter().position(|t| t.id == old.id))
                    .unwrap_or_default();
                let previous = self
                    .s
                    .data
                    .collectives
                    .get(self.s.collective)
                    .map(|g| &g.id);
                if let Some(i) = data
                    .collectives
                    .iter()
                    .position(|g| Some(&g.id) == previous)
                {
                    self.s.collective = i
                } else {
                    self.s.collective = 0;
                    self.s.qr = None
                }
                self.s.reconcile_downloads(&data);
                if self.s.live
                    && (self.s.node().sharing() != data.devices[0].sharing()
                        || self
                            .s
                            .data
                            .collectives
                            .iter()
                            .map(|g| &g.pending_redemptions)
                            .ne(data.collectives.iter().map(|g| &g.pending_redemptions)))
                {
                    self.motion.trigger_pop();
                }
                let collective_added =
                    self.s.live && data.collectives.len() > self.s.data.collectives.len();
                self.s
                    .tests
                    .retain(|id, _| data.bindings.iter().any(|b| &b.binding_id == id));
                self.s.live = true;
                self.s.data = *data;
                if collective_added && self.s.onboarding_active && self.s.onboarding_step == 2 {
                    self.paste = Some(String::new());
                    self.fill_group = Some(String::new());
                    self.clipboard_ticket = None;
                    self.group_done();
                }
                if self.s.message == "Connecting…" || self.s.message == "Computer offline" {
                    self.s.message.clear()
                }
                if let Some(i) = self
                    .s
                    .data
                    .collectives
                    .iter()
                    .position(|g| Some(&g.id) == self.created.as_ref())
                {
                    self.created = None;
                    if self.s.sheet == Sheet::PairMobile {
                        self.pair_phone(i)
                    } else if self.s.sheet == Sheet::CreateCollective
                        || self.s.onboarding_active && self.s.onboarding_step == 2
                    {
                        self.invite(i)
                    }
                }
            }
            Event::Offline => {
                if self.s.live {
                    self.motion.trigger_pop();
                }
                self.s.live = false;
                self.s.message = "Computer offline".into();
                self.s.qr = None;
                self.dragging = false
            }
            Event::Token(t) => {
                copy(cx, t);
                self.s.copied_at = Some(std::time::Instant::now());
                self.s.message.clear()
            }
            Event::Tools(tools) => self.s.harness_status = tools,
            Event::Finished(id, result) => {
                self.motion.flash(Area::Models);
                self.s.downloading.remove(&id);
                self.s.message = match result {
                    Ok(()) => "Download complete.".into(),
                    Err(e) => {
                        kind = ToastKind::Error;
                        format!("Download failed. {e}")
                    }
                }
            }
            Event::Failed(cmd, error) => {
                self.s
                    .downloading
                    .remove(&cmd.download_id().unwrap_or_default());
                match cmd {
                    Command::Catalog(1, _, _) => self.s.searching = false,
                    Command::Catalog(..) | Command::ImportLocal(..) => self.s.importing = false,
                    Command::Invite(_, _, generation) | Command::PairPhone(_, generation) => {
                        if generation != self.s.invite_generation {
                            return;
                        }
                        self.s.invite_loading = false;
                    }
                    Command::Create(_) | Command::JoinCollective(_) => {
                        self.s.group_busy = false;
                        self.s.advance_after_group = false;
                    }
                    _ => {}
                }
                kind = ToastKind::Error;
                self.s.message = error;
            }
            Event::Created(id) => {
                self.group_done();
                self.fill_group = Some(String::new());
                self.created = Some(id);
                self.s.message = "Collective created.".into()
            }
            Event::Joined => {
                self.group_done();
                self.clipboard_ticket = None;
                self.motion.flash(Area::Collective);
                if matches!(self.s.sheet, Sheet::JoinCollective | Sheet::QrInvite) {
                    self.s.sheet = Sheet::None
                }
                self.paste = Some(String::new());
                self.s.message = "Collective joined.".into()
            }
            Event::Completed { saved, pair_phone } => {
                if saved {
                    self.s.data.onboarding_completed = true;
                }
                self.s.onboarding_active = false;
                self.s.qr = None;
                self.s.navigate(Page::Home);
                self.s.message = if saved {
                    "Setup complete".into()
                } else {
                    "Update Popcorn to save setup.".into()
                };
                if pair_phone {
                    self.pair_phone(self.s.collective);
                }
            }
            Event::TestResult(id, result) => {
                self.s.message = if result.is_ok() {
                    "Endpoint ready"
                } else {
                    kind = ToastKind::Error;
                    "Test failed"
                }
                .into();
                self.s.tests.insert(id, Some(result));
            }
            Event::UpdateState(state) => {
                let available = matches!(state, UpdateState::Available(_));
                if available {
                    self.s.later = false;
                }
                if !self.silent_check
                    && matches!(
                        state,
                        UpdateState::Error(_)
                            | UpdateState::UpToDate
                            | UpdateState::RestartRequired
                    )
                {
                    self.motion.notify(
                        state.label(),
                        if matches!(state, UpdateState::Error(_)) {
                            ToastKind::Error
                        } else {
                            ToastKind::Success
                        },
                    );
                }
                self.s.update = state;
                if available && self.prefs.auto_update {
                    self.install();
                }
            }
            Event::Catalog(index, entries) => {
                if index == 1 {
                    self.s.searching = false;
                    self.s.searched = true;
                } else {
                    self.s.importing = false;
                }
                self.s.message.clear();
                self.s.extra[index - 1] = entries
            }
            Event::Message(m) => {
                if m == "Model imported" {
                    self.s.importing = false;
                }
                if m.starts_with("Couldn’t") || m.starts_with("Sync stopped") {
                    kind = ToastKind::Error;
                }
                self.s.message = m
            }
            Event::Ticket(id, generation, qr) => {
                if generation != self.s.invite_generation {
                    return;
                }
                self.s.invite_loading = false;
                self.s.message.clear();
                if self.s.live
                    && (matches!(self.s.sheet, Sheet::QrInvite | Sheet::PairMobile)
                        || self.s.onboarding_active)
                    && self
                        .s
                        .data
                        .collectives
                        .get(self.s.collective)
                        .is_some_and(|g| g.id == id)
                {
                    self.s.qr = Some(qr);
                    if self.s.sheet != Sheet::PairMobile {
                        self.s.message = "Invite ready".into()
                    }
                }
            }
        }
        if announce && !self.s.message.is_empty() {
            self.motion.notify(self.s.message.clone(), kind);
        }
        cx.notify()
    }
    pub fn restore_update(&mut self, state: UpdateState, cx: &mut Cx) {
        self.s.update = state;
        cx.notify();
    }
    fn group_done(&mut self) {
        self.s.group_busy = false;
        if std::mem::take(&mut self.s.advance_after_group)
            && self.s.onboarding_active
            && self.s.onboarding_step == 2
        {
            self.go_to_step(3);
        }
    }
    fn rail(&self, p: Palette, cx: &Cx) -> Div {
        let mut rail = col()
            .w(px(292.))
            .h_full()
            .bg(p.paper)
            .border_r_1()
            .border_color(p.line)
            .p(px(16.))
            .gap(px(4.))
            .child(
                row()
                    .h(px(52.))
                    .px(px(12.))
                    .child(self.brand(p, cx))
                    .child(title("Popcorn")),
            );
        for (i, (page, glyph)) in [
            (Page::Home, "house"),
            (Page::Usage, "chart-column"),
            (Page::Endpoints, "network"),
            (Page::Models, "boxes"),
            (Page::Settings, "settings"),
        ]
        .into_iter()
        .enumerate()
        {
            let active = self.s.page == page;
            let color = if active { p.on_key } else { p.muted };
            let count = match page {
                Page::Home => Some(
                    self.s
                        .data
                        .collectives
                        .iter()
                        .map(|g| g.pending_redemptions.len())
                        .sum::<usize>()
                        .to_string(),
                ),
                Page::Settings if matches!(self.s.update, UpdateState::Available(_)) => {
                    Some("1".into())
                }
                Page::Models => Some(
                    self.s
                        .data
                        .requests
                        .iter()
                        .filter(|r| !r.accepted)
                        .count()
                        .to_string(),
                ),
                _ => None,
            };
            let base = row()
                .px(px(16.))
                .h(px(48.))
                .rounded_full()
                .text_size(px(14.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .when(active, |d| d.bg(p.selected))
                .child(icon(glyph, color))
                .child(page.label())
                .child(space())
                .children(count.filter(|n| !n.starts_with('0')).map(|n| {
                    tag(
                        n,
                        if page == Page::Home {
                            p.amber
                        } else if active {
                            rgb(0xffffff)
                        } else {
                            p.muted
                        },
                        if page == Page::Home {
                            p.warn
                        } else if active {
                            p.fill
                        } else {
                            p.key
                        },
                    )
                    .font_family(MONO)
                }));
            rail = rail.child(click(("nav", i), base, cx, move |v, _| {
                if page == Page::Settings {
                    v.settings()
                } else {
                    v.s.navigate(page)
                }
            }));
        }
        let mut devices = col()
            .gap_0()
            .rounded(px(16.))
            .bg(p.surface)
            .overflow_hidden();
        for (i, d) in self.s.data.devices.iter().enumerate() {
            let active = self.s.selected == i;
            let base = row()
                .h(px(86.))
                .px(px(14.))
                .when(i == 0, |b| b.rounded_t(px(16.)))
                .when(i + 1 == self.s.data.devices.len(), |b| b.rounded_b(px(16.)))
                .when(active, |b| b.bg(p.selected).text_color(p.on_key))
                .child(hardware_tile(&d.targets_summary, p))
                .child(
                    col()
                        .gap_0()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate()
                                .child(d.name.clone()),
                        )
                        .child(
                            label(d.targets_summary.clone(), p)
                                .truncate()
                                .when(active, |b| b.text_color(p.muted_key)),
                        )
                        .child(
                            label(
                                match d.sharing() {
                                    Sharing::Serving => "Serving",
                                    Sharing::Ready => "Ready",
                                    Sharing::Paused => "Paused by you",
                                    Sharing::Quiet => "Quiet Hours",
                                    Sharing::ManualOff => "Manual sharing off",
                                    Sharing::Standby => "Standby",
                                },
                                p,
                            )
                            .when(active, |d| d.text_color(p.on_key)),
                        ),
                )
                .child(div().size(px(9.)).rounded_full().bg(match d.sharing() {
                    Sharing::Ready | Sharing::Serving => p.green,
                    Sharing::Paused | Sharing::Quiet => p.amber,
                    _ => p.muted,
                }));
            if i > 0 {
                devices = devices.child(separator(p).ml(px(60.)).mr(px(14.)))
            }
            devices = devices.child(click(("node", i), base, cx, move |v, _| {
                v.s.selected = i;
                v.s.navigate(Page::Home)
            }));
        }
        let paused = matches!(
            self.s.node().sharing(),
            Sharing::Paused | Sharing::ManualOff
        );
        let actions = row()
            .child(
                button(
                    "quick",
                    if paused { "Resume" } else { "Quick Pause" },
                    cx,
                    move |v, _| {
                        v.send(Command::Control(if paused {
                            TrayCommand::Resume
                        } else {
                            TrayCommand::Pause
                        }))
                    },
                )
                .flex_1()
                .bg(p.subcard),
            )
            .child(click(
                "theme-toggle",
                row()
                    .size(px(38.))
                    .rounded_full()
                    .bg(p.subcard)
                    .justify_center()
                    .child(icon(if self.s.dark { "sun" } else { "moon" }, p.ink)),
                cx,
                |v, cx| v.theme(cx),
            ));
        rail.child(click(
            "devices-heading",
            title(if self.s.data.devices.len() == 1 {
                "This Computer"
            } else {
                "My Devices"
            })
            .text_size(px(16.))
            .mt(px(24.))
            .mb(px(8.))
            .ml(px(12.)),
            cx,
            |v, _| v.s.navigate(Page::Home),
        ))
        .child(devices)
        .child(space())
        .child(actions)
    }
}
impl Render for Desktop {
    fn render(&mut self, w: &mut Window, cx: &mut Cx) -> impl IntoElement {
        if self.motion.opening(self.s.sheet) {
            let input = match self.s.sheet {
                Sheet::JoinCollective => Some(&self.ticket),
                Sheet::CreateCollective => Some(&self.collective_name),
                Sheet::RequestModel if !self.s.data.collectives.is_empty() => Some(&self.request),
                _ => None,
            };
            if let Some(input) = input {
                input.update(cx, |input, cx| input.focus(w, cx));
            } else {
                self.dialog_focus.focus(w, cx);
            }
        }
        self.motion.sync(&self.s, cx);
        let p = if self.s.dark {
            Palette::dark()
        } else {
            Palette::light()
        };
        let root = div()
            .capture_key_down(cx.listener(|v, e: &KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" && v.s.sheet != Sheet::None {
                    v.dismiss();
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .relative()
            .flex()
            .size_full()
            .bg(p.canvas)
            .text_color(p.ink)
            .font_family("Public Sans")
            .text_size(px(15.))
            .line_height(relative(1.45));

        if !self.s.live {
            if self.motion.starting() {
                return root.items_center().justify_center().child(
                    col()
                        .items_center()
                        .child(self.brand(p, cx))
                        .child(label("Starting Popcorn…", p)),
                );
            }
            return root.items_center().justify_center().child(
                panel(p)
                    .items_center()
                    .child(self.brand(p, cx))
                    .child(title("Offline"))
                    .child(label("Start Popcorn on this computer.", p))
                    .child(primary("retry", "Reconnect", p, cx, |v, _| {
                        v.send(Command::Refresh)
                    })),
            );
        }
        if let Some(name) = self.fill_alias.take() {
            self.alias.update(cx, |input, cx| {
                input.set_value(name, w, cx);
                if self.focus_name {
                    input.focus(w, cx)
                }
            });
            self.focus_name = false
        }
        if let Some(ticket) = self.paste.take() {
            self.ticket
                .update(cx, |input, cx| input.set_value(ticket, w, cx))
        }
        for (input, value) in [
            (&self.request, self.fill_request.take()),
            (&self.collective_name, self.fill_group.take()),
            (&self.catalog_inputs[0], self.fill_catalog[0].take()),
            (&self.catalog_inputs[1], self.fill_catalog[1].take()),
        ] {
            if let Some(value) = value {
                input.update(cx, |input, cx| input.set_value(value, w, cx));
            }
        }
        let quota = self.s.node().quota_gb as f32;
        if !self.dragging && self.slider.read(cx).value().start() != quota {
            self.slider
                .update(cx, |slider, cx| slider.set_value(quota, w, cx));
        }
        let mut bar = row()
            .h(px(68.))
            .flex_shrink_0()
            .px(px(28.))
            .border_b_1()
            .border_color(p.line)
            .child(title(self.s.page.label()).text_size(px(22.)))
            .child(space());
        if self.s.onboarding_active {
            return root
                .child(self.onboarding(p, cx))
                .children(self.motion.toast(p));
        }
        if !self.s.downloading.is_empty() || matches!(self.s.update, UpdateState::Downloading) {
            bar = bar.child(tag("Downloading…", p.on_key, p.selected));
        }
        bar = bar.child(tag("Connected", p.green, p.good));
        let content = match self.s.page {
            Page::Home => self.home(p, cx),
            Page::Usage => self.usage(p, cx),
            Page::Endpoints => self.endpoints(p, cx),
            Page::Models => self.models(p, cx),
            Page::Settings => self.settings_form(p, cx),
        };
        let scroll = div()
            .id(format!("page-{:?}", self.s.page))
            .flex_1()
            .overflow_y_scroll()
            .child(
                content
                    .relative()
                    .top(px(10. * (1. - self.motion.page())))
                    .opacity(self.motion.page())
                    .max_w(px(960.))
                    .mx_auto()
                    .p(px(28.))
                    .gap(px(20.)),
            );
        root.child(self.rail(p, cx))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .gap_0()
                    .child(bar)
                    .children(self.update_banner(p, cx))
                    .child(scroll),
            )
            .when(self.s.sheet != Sheet::None, |b| b.child(self.sheet(p, cx)))
            .children(self.motion.toast(p))
    }
}
