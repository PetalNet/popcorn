use crate::state::TrayCommand;
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem},
};

const ITEMS: [(&str, TrayCommand); 5] = [
    ("Open Popcorn", TrayCommand::Open),
    ("Pause 2h", TrayCommand::Pause),
    ("Resume Sharing", TrayCommand::Resume),
    ("Stop Now", TrayCommand::Stop),
    ("Quit", TrayCommand::Quit),
];

pub fn install() -> anyhow::Result<TrayIcon> {
    let menu = Menu::new();
    for (label, _) in ITEMS {
        menu.append(&MenuItem::with_id(label, label, true, None))?;
    }
    let mut pixels = Vec::with_capacity(36 * 36 * 4);
    for y in 0..36 {
        for x in 0..36 {
            let x = x as f32 + 0.5 - 18.;
            let y = y as f32 + 0.5;
            let puff = [(-8., 12.), (0., 8.), (8., 12.)]
                .into_iter()
                .map(|(a, b)| (x - a).hypot(y - b) - 5.8)
                .fold(f32::INFINITY, f32::min);
            let rim = (x.abs() - 13.).max(0.).hypot(y - 16.) - 2.;
            let cup = (x.abs() - 12.5 + (y - 17.) * 0.19)
                .max(16. - y)
                .max(y - 33.)
                .min(rim);
            let stripe = ((x.abs() - 4.6).abs() - 1.7).max(19. - y).max(y - 31.);
            let coverage = |d: f32| (0.5 - d).clamp(0., 1.);
            let ink = cup.min(puff);
            let (color, alpha) = if cfg!(target_os = "macos") {
                ([0; 3], coverage(ink.max(-stripe)))
            } else {
                let mix = coverage(cup.max(-stripe));
                let color = std::array::from_fn::<_, 3, _>(|i| {
                    ([242., 240., 235.][i] * (1. - mix) + [10., 98., 232.][i] * mix) as u8
                });
                (color, coverage(ink))
            };
            pixels.extend(color);
            pixels.push((alpha * 255.).round() as u8);
        }
    }
    let builder = TrayIconBuilder::new();
    let icon = Icon::from_rgba(pixels, 36, 36)?;
    #[cfg(target_os = "macos")]
    let builder = builder.with_icon_templated(icon);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.with_icon(icon);
    Ok(builder
        .with_tooltip("Popcorn")
        .with_menu(Box::new(menu))
        .build()?)
}
pub fn next() -> Option<TrayCommand> {
    let e = MenuEvent::receiver().try_recv().ok()?;
    ITEMS
        .iter()
        .find(|(name, _)| e.id.as_ref() == *name)
        .map(|(_, cmd)| *cmd)
}
