use crate::state::TrayCommand;
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem},
};

const ITEMS: [(&str, TrayCommand); 5] = [
    ("Open Popcorn", TrayCommand::Open),
    ("Pause 2h", TrayCommand::Pause),
    ("Resume Auto", TrayCommand::Resume),
    ("Stop Now (0s VRAM Reap)", TrayCommand::Stop),
    ("Quit", TrayCommand::Quit),
];

pub fn install() -> anyhow::Result<TrayIcon> {
    let menu = Menu::new();
    for (label, _) in ITEMS {
        menu.append(&MenuItem::with_id(label, label, true, None))?;
    }
    // A striped popcorn carton with three kernels, drawn at 2x.
    let mut pixels = Vec::new();
    for y in 0i32..36 {
        for x in 0i32..36 {
            let kernel = [(10, 11), (18, 7), (26, 11)]
                .iter()
                .any(|(a, b)| (x - a).pow(2) + (y - b).pow(2) <= 36);
            let carton = (13..33).contains(&y) && (x - 18).abs() <= 14 - y / 6;
            pixels.extend(if carton && x % 8 < 4 {
                [10, 98, 232, 255]
            } else if carton || kernel {
                [242, 240, 235, 255]
            } else {
                [0; 4]
            });
        }
    }
    Ok(TrayIconBuilder::new()
        .with_tooltip("Popcorn")
        .with_menu(Box::new(menu))
        .with_icon(Icon::from_rgba(pixels, 36, 36)?)
        .build()?)
}
pub fn next() -> Option<TrayCommand> {
    let e = MenuEvent::receiver().try_recv().ok()?;
    ITEMS
        .iter()
        .find(|(name, _)| e.id.as_ref() == *name)
        .map(|(_, cmd)| *cmd)
}
