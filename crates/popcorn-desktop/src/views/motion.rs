#[test]
fn easing_starts_fast_and_settles() {
    assert_eq!(ease(0.), 0.);
    assert_eq!(ease(0.5), 0.875);
    assert_eq!(ease(1.2), 1.);
    assert_eq!(ease(-0.1), 0.);
}

use super::{
    Cx, Div, FontWeight, Page, Palette, ParentElement, Rgba, Sheet, State, Styled, div, panel, px,
    row,
};
use std::time::{Duration, Instant};

fn ease(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
}
fn elapsed(start: Instant) -> f32 {
    start.elapsed().as_secs_f32() * 1000.
}

#[derive(Clone, Copy, PartialEq, Default)]
pub(super) enum Area {
    #[default]
    General,
    Name,
    Sharing,
    Tools,
    Updates,
    Appearance,
    Collective,
    Storage,
    Models,
    Installed,
    Requests,
    Endpoint,
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Pop {
    Launch,
    Click,
    Change,
}
pub(super) enum ToastKind {
    Info,
    Success,
    Error,
}
pub(super) struct Motion {
    timer: Option<super::Task<()>>,
    next_wake: Option<Instant>,
    born: Instant,
    starting: bool,
    pop: Instant,
    profile: Pop,
    page: Page,
    setup: bool,
    step: usize,
    sheet: Sheet,
    page_at: Option<Instant>,
    step_at: Option<Instant>,
    direction: f32,
    dialog_at: Option<Instant>,
    pulse: Option<(Area, Instant)>,
    toast: Option<(String, Instant, ToastKind)>,
}
impl Default for Motion {
    fn default() -> Self {
        Self {
            timer: None,
            next_wake: None,
            born: Instant::now(),
            starting: false,
            pop: Instant::now(),
            profile: Pop::Launch,
            page: Page::Home,
            setup: false,
            step: 0,
            sheet: Sheet::None,
            page_at: None,
            step_at: None,
            direction: 0.,
            dialog_at: None,
            pulse: None,
            toast: None,
        }
    }
}
impl Motion {
    pub fn trigger_pop(&mut self) {
        self.pop = Instant::now();
        self.profile = Pop::Change;
    }
    pub fn logo_click(&mut self) {
        self.pop = Instant::now();
        self.profile = Pop::Click;
    }
    pub fn starting(&self) -> bool {
        self.starting
    }
    pub fn popcorn(&self) -> (f32, Pop) {
        let duration = match self.profile {
            Pop::Launch => 620.,
            Pop::Click => 420.,
            Pop::Change => 260.,
        };
        ((elapsed(self.pop) / duration).min(1.), self.profile)
    }
    pub fn idle_lift(&self) -> f32 {
        if self.starting {
            1.2 * (1. - (elapsed(self.born) * 0.007).cos())
        } else {
            0.
        }
    }
    pub fn flash(&mut self, area: Area) {
        self.pulse = Some((area, Instant::now()));
    }
    pub fn feedback(&mut self, text: impl Into<String>) {
        self.notify(text, ToastKind::Info)
    }
    pub fn notify(&mut self, text: impl Into<String>, kind: ToastKind) {
        self.toast = Some((text.into(), Instant::now(), kind));
    }
    fn next_frame(&self) -> Option<Duration> {
        if self.starting
            || self
                .toast
                .as_ref()
                .is_some_and(|(_, t, _)| elapsed(*t) < 175.)
            || self.popcorn().0 < 1.
            || self.page() < 1.
            || self.step_offset() != 0.
            || self.dialog() < 1.
            || self.pulse.is_some_and(|(_, t)| elapsed(t) < 520.)
        {
            return Some(Duration::from_millis(16));
        }
        // Sleep through the still portion of a toast. A new action cancels this timer.
        let ms = elapsed(self.toast.as_ref()?.1);
        Some(Duration::from_millis((2425. - ms).max(16.) as u64))
    }
    pub fn tint(&self, area: Area, base: Rgba, p: Palette) -> Rgba {
        if let Some((key, start)) = self.pulse
            && key == area
        {
            let t = (elapsed(start) / 520.).min(1.);
            return base.blend(Rgba {
                a: 0.14 * (t * std::f32::consts::PI).sin().max(0.),
                ..p.blue
            });
        }
        base
    }
    pub fn card(&self, area: Area, p: Palette) -> Div {
        panel(p).bg(self.tint(area, p.panel, p))
    }
    pub fn page(&self) -> f32 {
        self.page_at.map_or(1., |t| ease(elapsed(t) / 170.))
    }
    pub fn step_offset(&self) -> f32 {
        self.direction * self.step_at.map_or(0., |t| 1. - ease(elapsed(t) / 190.))
    }
    pub fn dialog(&self) -> f32 {
        self.dialog_at.map_or(1., |t| ease(elapsed(t) / 150.))
    }
    pub fn toast(&self, p: Palette) -> Option<Div> {
        let (message, start, kind) = self.toast.as_ref()?;
        let ms = elapsed(*start);
        let t = ease(ms / 175.) * ease((2600. - ms) / 175.);
        Some(
            row()
                .absolute()
                .right(px(24.))
                .bottom(px(20.))
                .opacity(t)
                .rounded_full()
                .px(px(16.))
                .h(px(40.))
                .gap(px(9.))
                .border_1()
                .border_color(p.float)
                .bg(p.subcard)
                .text_color(p.ink)
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(div().size(px(8.)).rounded_full().bg(match kind {
                    ToastKind::Info => p.blue,
                    ToastKind::Success => p.green,
                    ToastKind::Error => p.red,
                }))
                .child(div().max_w(px(380.)).truncate().child(message.clone())),
        )
    }
    pub fn opening(&self, sheet: Sheet) -> bool {
        sheet != Sheet::None && sheet != self.sheet
    }
    fn schedule(&mut self, delay: Duration) -> bool {
        let wake = Instant::now() + delay;
        if self.next_wake.is_some_and(|next| next <= wake) {
            return false;
        }
        self.next_wake = Some(wake);
        true
    }
    pub fn sync(&mut self, s: &State, cx: &Cx) {
        if self.page != s.page || self.setup != s.onboarding_active {
            self.page = s.page;
            self.setup = s.onboarding_active;
            self.page_at = Some(Instant::now());
            self.step = s.onboarding_step;
            self.step_at = None;
        }
        if self.step != s.onboarding_step {
            self.direction = s.onboarding_step as f32 - self.step as f32;
            self.step = s.onboarding_step;
            self.step_at = Some(Instant::now());
        }
        if self.sheet != s.sheet {
            self.sheet = s.sheet;
            self.dialog_at = (s.sheet != Sheet::None).then(Instant::now);
        }
        self.starting = !s.live && elapsed(self.born) < 2500.;
        let copied = s
            .copied_at
            .map(|t| Duration::from_secs(2).saturating_sub(t.elapsed()));
        let Some(delay) = self.next_frame().into_iter().chain(copied).min() else {
            return;
        };
        if !self.schedule(delay) {
            return;
        }
        self.timer = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(delay).await;
            let _ = view.update(cx, |v, cx| {
                let m = &mut v.motion;
                m.next_wake = None;
                if v.s.copied_at.is_some_and(|t| elapsed(t) >= 2000.) {
                    v.s.copied_at = None;
                }
                if m.toast
                    .as_ref()
                    .is_some_and(|(_, at, _)| elapsed(*at) >= 2600.)
                {
                    m.toast = None;
                }
                cx.notify();
            });
        }));
    }
}

#[test]
fn settled_motion_has_no_frame_timer() {
    let mut m = Motion {
        pop: Instant::now() - Duration::from_secs(2),
        ..Default::default()
    };
    assert_eq!(m.next_frame(), None);
    m.trigger_pop();
    assert_eq!(m.next_frame(), Some(Duration::from_millis(16)));
}

#[test]
fn animations_preempt_toast_sleep() {
    let mut m = Motion {
        pop: Instant::now() - Duration::from_secs(2),
        toast: Some((
            "Saved".into(),
            Instant::now() - Duration::from_millis(400),
            ToastKind::Success,
        )),
        ..Default::default()
    };
    let sleep = m.next_frame().unwrap();
    assert!(sleep > Duration::from_secs(1));
    assert!(m.schedule(sleep));
    m.page_at = Some(Instant::now());
    let frame = m.next_frame().unwrap();
    assert!(m.schedule(frame));
    assert!(!m.schedule(sleep));
}
