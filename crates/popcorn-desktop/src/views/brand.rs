use super::*;
use motion::Pop;

impl Desktop {
    pub(super) fn brand(&self, p: Palette, cx: &Cx) -> Stateful<Div> {
        let (t, profile) = self.motion.popcorn();
        let (paper, edge, gold, stripe) = if self.s.dark {
            (rgb(0xf6f4ef), rgb(0x1e222b), rgba(0xffd60acc), p.on_key)
        } else {
            (p.warm, rgb(0xd8d4cc), rgb(0xf3d58d), p.selected)
        };
        let wave = |u: f32| (u.clamp(0., 1.) * std::f32::consts::PI).sin().max(0.);
        let (lift, squish, sparks) = match profile {
            Pop::Launch => (2.4 * (t * 13.).sin() * (-3. * t).exp() * (1. - t), 0., 1),
            Pop::Click => (
                2.4 * wave((t - 0.12) / 0.65),
                0.12 * wave(t / 0.2) - 0.055 * wave((t - 0.2) / 0.45)
                    + 0.06 * wave((t - 0.7) / 0.3),
                2,
            ),
            Pop::Change => (0., 0., 0),
        };
        let lift = lift + self.motion.idle_lift();
        let art = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let pos = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
                let at = |x: f32, y: f32| {
                    pos(
                        18. + (x - 18.) * (1. + squish),
                        34. + (y - 34.) * (1. - squish) - lift,
                    )
                };
                let mut dot = |x, y, r: f32, color: Rgba| {
                    window.paint_quad(
                        fill(
                            Bounds::new(pos(x - r, y - r), size(px(2. * r), px(2. * r))),
                            color,
                        )
                        .corner_radii(px(r)),
                    )
                };
                for (i, (x, y)) in [(10., 15.), (26., 15.), (18., 11.)].into_iter().enumerate() {
                    let hop = match profile {
                        Pop::Launch => 3.4 * wave((t - [0.08, 0.32, 0.2][i]) / 0.5),
                        Pop::Click => 3. * wave((t - 0.15 - 0.055 * i as f32) / 0.53),
                        Pop::Change => {
                            if i == 2 {
                                2.6 * wave(t)
                            } else {
                                0.
                            }
                        }
                    };
                    let y = (y - lift - hop).max(5.5);
                    for (r, c) in [(3.5, edge), (2.75, paper)] {
                        for (dx, dy) in [(-2.5, 0.6), (0., -1.5), (2.5, 0.6), (0., 2.5)] {
                            dot(x + dx, y + dy, r, c);
                        }
                    }
                    dot(x + 0.7, y + 0.8, 1.1, gold);
                }
                for i in 0..sparks {
                    let u = ((t - 0.14) / 0.74).clamp(0., 1.);
                    dot(
                        18. + (10. + 4. * u) * if i == 0 { 1. } else { -1. },
                        9. - 6. * wave(u),
                        1.2,
                        Rgba {
                            a: wave(u) * (1. - u),
                            ..gold
                        },
                    );
                }
                let mut cup = PathBuilder::fill();
                cup.move_to(at(5., 18.));
                cup.line_to(at(31., 18.));
                cup.line_to(at(28., 31.));
                cup.curve_to(at(24., 34.), at(27.5, 34.));
                cup.line_to(at(12., 34.));
                cup.curve_to(at(8., 31.), at(8.5, 34.));
                cup.close();
                if let Ok(path) = cup.build() {
                    window.paint_path(path, p.fill);
                }
                for x in [11., 21.] {
                    window.paint_quad(fill(
                        Bounds::from_corners(at(x, 18.), at(x + 4., 34.)),
                        stripe,
                    ));
                }
                window.paint_quad(
                    fill(Bounds::from_corners(at(3., 16.), at(33., 20.)), p.fill)
                        .corner_radii(px(2.)),
                );
            },
        )
        .size(px(36.));
        div()
            .id("brand")
            .size(px(36.))
            .cursor_pointer()
            .child(art)
            .on_click(cx.listener(|v, _, _, cx| {
                v.motion.logo_click();
                cx.notify()
            }))
    }
}

#[derive(PartialEq, Debug)]
enum HardwareVendor {
    AppleSilicon,
    Nvidia,
    Amd,
    Intel,
    Cpu,
}
impl HardwareVendor {
    fn detect(text: &str) -> Self {
        let text = text.to_ascii_lowercase();
        let has = |keys: &[&str]| keys.iter().any(|k| text.contains(k));
        if has(&["nvidia", "cuda", "rtx", "gtx", "geforce", "quadro", "tesla"]) {
            Self::Nvidia
        } else if has(&["amd", "radeon", "rocm", "ryzen", "rx "]) {
            Self::Amd
        } else if has(&["intel", "iris", "xeon", "arc "]) {
            Self::Intel
        } else if has(&["apple", "metal", "mlx"])
            || text
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|s| s.strip_prefix('m').is_some_and(|n| n.parse::<u8>().is_ok()))
        {
            Self::AppleSilicon
        } else {
            Self::Cpu
        }
    }
}
pub(super) fn hardware_tile(summary: &str, p: Palette) -> Div {
    row()
        .size(px(34.))
        .flex_shrink_0()
        .justify_center()
        .rounded(px(10.))
        .bg(p.warm)
        .child(hardware_glyph(summary, px(23.), p.tile_ink))
}
pub(super) fn hardware_glyph(summary: &str, size: Pixels, color: Rgba) -> Div {
    use HardwareVendor::*;
    let (shape, accent) = match HardwareVendor::detect(summary) {
        AppleSilicon => (
            r#"<rect x="3" y="3" width="18" height="18" rx="5"/><path d="M8 16V8l4 5 4-5v8"/>"#,
            None,
        ),
        Nvidia => (
            r#"<path d="M1 4h2v14h16l3-3V6H3m3 12v2h8"/><circle cx="8" cy="12" r="3"/><circle cx="17" cy="12" r="3"/><path d="m8 11v2m9-2v2"/>"#,
            Some(0x66b52b),
        ),
        Amd => (
            r#"<path d="M3 5q0-2 2-2h11l5 5v11q0 2-2 2H5q-2 0-2-2ZM8 16V8h6l2 2v6Z"/>"#,
            Some(0xeb4545),
        ),
        Intel => (
            r#"<rect x="4" y="4" width="16" height="16" rx="4"/><path d="M8 1v3m8-3v3M1 8h3m-3 8h3M9 10h6v5H9zm11-2h3m-3 8h3M8 20v3"/>"#,
            Some(0x308bff),
        ),
        Cpu => (
            r#"<rect x="4" y="4" width="16" height="16" rx="2"/><path d="M8 1v3m4-3v3m4-3v3M1 8h3m-3 4h3m-3 4h3m16-8h3m-3 4h3m-3 4h3M8 20v3m4-3v3m4-3v3M9 9h6v6H9Z"/>"#,
            None,
        ),
    };
    let data = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" fill="none" stroke="black" stroke-width="1.9" stroke-linejoin="round" stroke-linecap="round">{shape}</svg>"#
    );
    div()
        .relative()
        .size(size)
        .flex_shrink_0()
        .child(svg().size(size).data(data.as_bytes()).text_color(color))
        .when_some(accent, |d, a| {
            d.child(
                div()
                    .absolute()
                    .right_0()
                    .bottom_0()
                    .rounded_full()
                    .size(size * 0.23)
                    .bg(rgb(a)),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::HardwareVendor;
    #[test]
    fn recognize_hardware() {
        use HardwareVendor::*;
        for (summary, expected) in [
            ("2× RTX 3060", Nvidia),
            ("Metal · M4", AppleSilicon),
            ("M2 Max", AppleSilicon),
            ("Radeon RX 7600", Amd),
            ("Intel Arc", Intel),
            ("Generic CPU", Cpu),
        ] {
            assert_eq!(HardwareVendor::detect(summary), expected);
        }
    }
}
