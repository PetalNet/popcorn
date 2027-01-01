mod endpoints;
mod home;
mod models;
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
    [House, ChartColumn, Boxes, Monitor, Popcorn, QrCode]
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
    col().bg(p.paper).rounded(px(16.)).px(px(20.)).py(px(18.))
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
            action(v, cx);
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
pub struct Desktop {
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
        let search = cx.new(|cx| {
            InputState::new(w, cx).placeholder("Search models, Nodes or Compute Targets")
        });
        let request = cx.new(|cx| InputState::new(w, cx).placeholder("Catalog model name or ID"));
        cx.subscribe(&search, |v, _, _: &InputEvent, cx| {
            v.s.limit = 30;
            cx.notify()
        })
        .detach();
        let slider = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(120.)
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
        Theme::change(ThemeMode::Light, Some(w), cx);
        Self {
            s: State::new(),
            tx,
            search,
            request,
            catalog_inputs: ["Search Hugging Face GGUF", "Local JSON manifest path"]
                .map(|hint| cx.new(|cx| InputState::new(w, cx).placeholder(hint))),
            collective_name: cx.new(|cx| InputState::new(w, cx).placeholder("Collective name")),
            hours: cx.new(|cx| InputState::new(w, cx).placeholder("23:00–07:00")),
            slider,
            dragging: false,
        }
    }
    fn theme(&mut self, cx: &mut Cx) {
        self.s.toggle();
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
        if matches!(c, Command::Update) {
            self.s.update_status = "Checking…".into();
            let _ = self.tx.send(c);
        } else if self.s.live || matches!(c, Command::Refresh) {
            self.s.message = match c {
                Command::Accept(..) | Command::Install(..) => "Requesting download…",
                Command::Catalog(..) => "Loading catalog…",
                _ => "Connecting…",
            }
            .into();
            if self.tx.send(c).is_err() {
                self.s.message = "Node client unavailable".into()
            }
        } else {
            self.s.simulate(&c)
        }
    }
    pub fn receive(&mut self, e: Event, cx: &mut Cx) {
        match e {
            Event::Live(mut data) => {
                if self.dragging && self.s.live {
                    data.devices[0].quota_gb = self.s.node().quota_gb;
                }
                if !self.s.live {
                    self.s.sheet = Sheet::None;
                    self.s.qr = None;
                    self.s.collective = 0;
                    self.dragging = false;
                }
                self.s.live = true;
                self.s.selected = 0;
                if self.s.target >= data.targets.len() {
                    self.s.target = 0;
                }
                self.s.data = *data;
                if self.s.message == "Connecting…" {
                    self.s.message.clear();
                }
            }
            Event::Offline => {
                if self.s.live {
                    let dark = self.s.dark;
                    let page = self.s.page;
                    self.s = State::new();
                    self.s.dark = dark;
                    self.s.page = page;
                } else if self.s.message == "Connecting…" {
                    self.s.message = "Node unavailable".into();
                }
            }
            Event::Update(m) => self.s.update_status = m,
            Event::Catalog(index, entries) => {
                if self.s.live {
                    self.s.message = format!("{} models", entries.len());
                    self.s.extra[index - 1] = entries;
                }
            }
            Event::Message(m) => self.s.message = m,
            Event::Ticket(id, qr) => {
                if self.s.live
                    && !self.s.pairing
                    && self.s.sheet == Sheet::QrInvite
                    && self
                        .s
                        .data
                        .collectives
                        .get(self.s.collective)
                        .is_some_and(|g| g.id == id)
                {
                    self.s.qr = Some(qr)
                }
            }
        }
        cx.notify()
    }
    fn rail(&self, p: Palette, cx: &Cx) -> Div {
        let mut rail = col()
            .w(px(308.))
            .h_full()
            .bg(p.paper)
            .border_r_1()
            .border_color(p.line)
            .p(px(20.))
            .gap(px(4.))
            .child(
                row()
                    .h(px(52.))
                    .px(px(12.))
                    .child(icon("popcorn", p.blue).size(px(28.)))
                    .child(title("Popcorn").text_size(px(22.))),
            );
        for (i, (page, glyph)) in [
            (Page::Home, "house"),
            (Page::Usage, "chart-column"),
            (Page::Endpoints, "network"),
            (Page::Models, "boxes"),
        ]
        .into_iter()
        .enumerate()
        {
            let active = self.s.page == page;
            let color = if active { p.on_key } else { p.muted };
            let count = match page {
                Page::Endpoints => Some(self.s.data.bindings.len().to_string()),
                Page::Models => Some(format!(
                    "{} req",
                    self.s.data.requests.iter().filter(|r| !r.accepted).count()
                )),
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
                .child(format!("{page:?}"))
                .child(space())
                .children(count.map(|n| {
                    tag(
                        n,
                        if active { rgb(0xffffff) } else { p.muted },
                        if active { p.fill } else { p.key },
                    )
                    .font_family(MONO)
                }));
            rail = rail.child(click(("nav", i), base, cx, move |v, _| v.s.navigate(page)));
        }
        let mut devices = col()
            .gap_0()
            .rounded(px(16.))
            .bg(p.surface)
            .overflow_hidden();
        for (i, d) in self.s.data.devices.iter().enumerate() {
            let active = self.s.selected == i;
            let base = row()
                .h(px(62.))
                .px(px(14.))
                .when(i == 0, |b| b.rounded_t(px(16.)))
                .when(i + 1 == self.s.data.devices.len(), |b| b.rounded_b(px(16.)))
                .when(active, |b| b.bg(p.selected).text_color(p.on_key))
                .child(
                    row()
                        .size(px(34.))
                        .justify_center()
                        .rounded(px(10.))
                        .bg(p.warm)
                        .child(icon("monitor", p.tile_ink)),
                )
                .child(
                    col()
                        .gap_0()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(d.name.clone()),
                        )
                        .child(
                            label(d.target.clone(), p).when(active, |b| b.text_color(p.muted_key)),
                        ),
                )
                .child(space())
                .when(d.running.is_some(), |b| {
                    b.child(
                        div()
                            .size(px(10.))
                            .rounded_full()
                            .bg(p.blue)
                            .border_1()
                            .border_color(p.surface),
                    )
                });
            devices = devices.child(click(("node", i), base, cx, move |v, _| v.s.selected = i));
        }
        let mut actions = row().justify_between().px(px(8.));
        for (i, glyph) in [
            "settings",
            if self.s.dark { "sun" } else { "moon" },
            "qr-code",
        ]
        .into_iter()
        .enumerate()
        {
            let base = row()
                .justify_center()
                .size(px(46.))
                .rounded_full()
                .bg(p.raised)
                .border_1()
                .border_color(p.float)
                .when(!self.s.dark, |b| b.shadow_sm())
                .child(icon(glyph, p.ink));
            actions = actions.child(click(("action", i), base, cx, move |v, cx| match i {
                0 => v.s.sheet = Sheet::Settings,
                1 => v.theme(cx),
                _ => v.invite(0),
            }));
        }
        rail.child(
            title("My Devices")
                .text_size(px(16.))
                .mt(px(24.))
                .mb(px(8.))
                .ml(px(12.)),
        )
        .child(devices)
        .child(space())
        .child(actions)
    }
}
impl Render for Desktop {
    fn render(&mut self, w: &mut Window, cx: &mut Cx) -> impl IntoElement {
        let p = if self.s.dark {
            Palette::dark()
        } else {
            Palette::light()
        };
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
            .child(title(format!("{:?}", self.s.page)).text_size(px(22.)))
            .child(space())
            .child(label(self.s.message.clone(), p));
        bar = if self.s.live {
            bar.child(tag("Live Node", p.green, p.good))
        } else {
            bar.child(tag("Sample data", p.muted, p.key)).child(
                button("connect", "Reconnect", cx, |v, _| v.send(Command::Refresh)).bg(p.key),
            )
        };
        let content = match self.s.page {
            Page::Home => self.home(p, cx),
            Page::Usage => self.usage(p),
            Page::Endpoints => self.endpoints(p, cx),
            Page::Models => self.models(p, cx),
        };
        let scroll = div()
            .id(format!("page-{:?}", self.s.page))
            .flex_1()
            .overflow_y_scroll()
            .child(content.max_w(px(960.)).mx_auto().p(px(28.)).gap(px(20.)));
        div()
            .relative()
            .flex()
            .size_full()
            .bg(p.canvas)
            .text_color(p.ink)
            .font_family("Public Sans")
            .text_size(px(15.))
            .line_height(relative(1.45))
            .child(self.rail(p, cx))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .gap_0()
                    .child(bar)
                    .child(scroll),
            )
            .when(self.s.sheet != Sheet::None, |b| b.child(self.sheet(p, cx)))
    }
}
