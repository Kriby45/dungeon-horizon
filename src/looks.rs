//! What the dungeons add to the game's own interface: the health of their bosses, and the gear to
//! salvage. After NoammAddons' BossBarHealth and SalvageOverlay.

use crate::cfg::{Cat, Feature, argb, checks, color, feature, is, on, ticked, toggle};
use crate::item;
use crate::pen::{Pen, WHITE};
use crate::text::{cut, plain};
use crate::world::World;
use mod_api::ScreenView;
use std::sync::Mutex;
use std::sync::PoisonError;

pub const FEATURES: &[Feature] = &[
    feature(
        Cat::Combat,
        "bossbar",
        "Bossbar Health",
        ["The health of the bosses, in numbers.", "La vie des boss, en chiffres."],
        &[checks("bossbar.who", "Bosses", &[("The Watcher", true), ("Thorn", true), ("F7 Withers", true)]), toggle("bossbar.hide", "Hide BossBar", false).tip("Hides the bar, and leaves its name.", "Cache la barre, et laisse son nom.")],
    ).rests(),
    feature(
        Cat::Loot,
        "salvage",
        "Salvage Overlay",
        ["Highlights the dungeon gear that can be salvaged.", "Surligne l'équipement de donjon à recycler."],
        &[color("salvage.color", "Highlight Color", 0xA000_FFFF, true), color("salvage.best", "50% stats Color", 0xA0FF_0000, true)],
    ).rests(),
];

/// The bars of the bosses that were asked for since the last frame: name, share, and place.
static BARS: Mutex<Vec<(String, f32, [f32; 2])>> = Mutex::new(Vec::new());
fn most(name: &str, floor: u8, master: bool) -> Option<f64> {
    let of = |n: usize, usual: f64, hard: f64| ticked("bossbar.who", n).then_some(if master { hard } else { usual });
    match name.trim() {
        "The Watcher" => of(0, 8.0 + f64::from(floor), 8.0 + f64::from(floor)),
        "Thorn" => of(1, 4.0, 6.0),
        "Maxor" => of(2, 1e8, 8e8),
        "Storm" => of(2, 4e8, 1e9),
        "Goldor" => of(2, 7.5e8, 1.2e9),
        "Necron" => of(2, 1e9, 1.4e9),
        _ => None,
    }
}
fn health(n: f64) -> String {
    match n {
        n if n >= 1e9 => format!("{}B", cut(n / 1e9, usize::from(n % 1e9 != 0.0))),
        n if n >= 1e6 => format!("{}M", (n / 1e6) as u64),
        n if n >= 1e3 => format!("{}k", (n / 1e3) as u64),
        n => format!("{n:.0}"),
    }
}
/// A bar of a boss is about to be drawn: whether it is ours to draw.
pub fn boss(w: &World, name: &str, share: f32, at: [i32; 2]) -> bool {
    if !on("bossbar") || !w.dungeon {
        return false;
    }
    let hide = is("bossbar.hide");
    let most = most(&plain(name), w.floor, w.master);
    let mut bars = BARS.lock().unwrap_or_else(PoisonError::into_inner);
    if bars.len() < 8 && (hide || most.is_some()) {
        let line = most.map_or(name.to_owned(), |most| format!("{name} §r§8- §a{}§7/§a{}§c❤", health((f64::from(share) * most).round()), health(most)));
        bars.push((line, if hide { -1.0 } else { share }, at.map(|n| n as f32)));
        return true;
    }
    false
}
/// Draws those that are ours.
pub fn bosses(pen: &mut Pen) {
    for (line, share, [x, y]) in std::mem::take(&mut *BARS.lock().unwrap_or_else(PoisonError::into_inner)) {
        if share >= 0.0 {
            // All of the bosses with a health to tell are withers but two: the bar is one of theirs.
            pen.rect([x, y, 182.0, 5.0], 0xFF00_0000);
            pen.rect([x + 1.0, y + 1.0, 180.0, 3.0], 0xFF3A_1A3A);
            pen.rect([x + 1.0, y + 1.0, (180.0 * share.clamp(0.0, 1.0)).round(), 3.0], 0xFFD6_00D6);
        }
        pen.middle(&line, [x + 91.0, y - 9.0], WHITE, 1.0);
    }
}

/// Under the items of a menu: the gear to salvage.
pub fn under(pen: &mut Pen, screen: &ScreenView<'_>) {
    if !on("salvage") {
        return;
    }
    let host = pen.host;
    let Some(menu) = host.screen_menu() else { return };
    // The own armour stands on slots 5 to 8 of the inventory.
    let own = screen.menu.is_none();
    for n in 0..menu.slot_count(host).unwrap_or(0) {
        if own && (5..9).contains(&n) {
            continue;
        }
        let Some(stack) = menu.slot(host, n).flatten() else { continue };
        let Some(boost) = item::tag(&stack).and_then(|t| item::entry(t, "baseStatBoostPercentage")).and_then(item::whole) else { continue };
        if item::id(&stack).ends_with("ICE_SPRAY_WAND") || item::name(host, &stack).contains('✪') {
            continue;
        }
        if let Some([x, y]) = host.screen_slot(n) {
            pen.rect([screen.rect[0] + x, screen.rect[1] + y, 16.0, 16.0], argb(if boost == 50 { "salvage.best" } else { "salvage.color" }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cfg::change;
    use crate::tests::{Fake, alone, drawn};

    #[test]
    fn a_boss_has_its_health_written() {
        let _alone = alone();
        change().switch("bossbar");
        let mut w = World::default();
        (w.dungeon, w.floor, w.master) = (true, 7, true);
        assert!(boss(&w, "§cNecron", 0.5, [389, 12]));
        assert!(!boss(&w, "§cSomeone", 0.5, [389, 31]));
        let log = drawn([960.0, 540.0], &Fake::default(), bosses);
        assert!(log.contains("700M") && log.contains("1,4B"), "{log}");
    }
}
