//! What keeps one alive, and what stands around for all: Odin's InvincibilityTimer and Devonian's
//! Deployables.

use crate::cfg::{Cat, Feature, argb, checks, choice, color, feature, is, on, pick, ticked, toggle};
use crate::hud::{Element, element};
use crate::item;
use crate::mark::Marks;
use crate::pen::{Pen, WHITE};
use crate::rooms::Point;
use crate::text::{cut, plain};
use crate::wire::{self, Body};
use crate::world::{Ground, What, World, far};
use mod_api::{ClientHost, DrawContext, EquipmentSlot, ItemStack, ParticleKey, ParticleOptions};
use std::f64::consts::TAU;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};

pub const FEATURES: &[Feature] = &[
    feature(
        Cat::Combat,
        "invincible",
        "Invincibility Timer",
        ["How long your masks and your Phoenix keep you alive, and when they are ready again.", "Combien de temps vos masques et votre Phénix vous protègent, et quand ils sont de nouveau prêts."],
        &[
            toggle("invincible.alert", "Invincibility Alert", true).tip("A title and a sound when one saves you.", "Un titre et un son quand l'un d'eux vous sauve."),
            toggle("invincible.tell", "Announce Invincibility", false).tip("Tells the party.", "Le dit à l'équipe."),
            toggle("invincible.dungeons", "Only In Dungeons", true),
            checks("invincible.items", "Displayed Items", &[("Spirit Mask", true), ("Bonzo Mask", true), ("Phoenix Pet", true)]),
            toggle("invincible.boss", "Show In Boss", false).tip("Only shows it during the boss.", "Ne l'affiche que pendant le boss."),
            pick("invincible.when", "Show", 0, &["Always", "Any", "When Active", "On Cooldown"]),
            color("invincible.worn", "Equipped Mask", 0xFFAA_00AA, false),
            toggle("invincible.slot", "Show on Item", true).tip("Shows the cooldown on the masks themselves.", "Montre le temps de recharge sur les masques eux-mêmes."),
            toggle("invincible.bar", "Display As Durability", false).on("invincible.slot"),
            color("invincible.cover", "Cooldown Color", 0xFF26_2626, true).on("invincible.slot"),
        ],
    ),
];

const NAMES: [&str; 3] = ["Spirit", "Bonzo", "Phoenix"];
const SKINS: [&str; 3] = [
    "9bbe721d7ad8ab965f08cbec0b834f779b5197f79da4aea3d13d253ece9dec2",
    "12716ecbf5b8da00b05f316ec6af61e8bd02805b21eb8e440151468dc656549c",
    "66b1b59bc890c9c97527787dde20600c8b86f6b9912d51a6bfcdb0e4c2aa3c97",
];
/// How long each protects, in ticks, and when it is ready again, in seconds.
const TIMES: [(u64, u64); 3] = [(60, 30), (60, 180), (80, 60)];
const MASKS: [[&str; 2]; 2] = [["SPIRIT_MASK", "STARRED_SPIRIT_MASK"], ["BONZO_MASK", "STARRED_BONZO_MASK"]];
fn saved(said: &str) -> Option<usize> {
    match said {
        "Second Wind Activated! Your Spirit Mask saved your life!" => Some(0),
        "Your Phoenix Pet saved you from certain death!" => Some(2),
        _ => {
            let mask = said.strip_prefix("Your ")?.strip_suffix("Bonzo's Mask saved your life!")?;
            // A sign and a space when it is starred.
            (mask.is_empty() || mask.ends_with(' ') && mask.chars().count() == 2).then_some(1)
        }
    }
}
/// How much of the cooldown of each mask is left, in thousandths, for the items drawn.
static LEFT: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

#[derive(Default)]
pub struct Gear {
    /// When the protection of each ends, when it is ready, and how long that takes.
    ends: [u64; 3],
    ready: [u64; 3],
    whole: [u64; 3],
}
impl Gear {
    /// What is left of a protection and of a cooldown.
    fn left(&self, n: usize, now: u64) -> [u64; 2] {
        [self.ends[n].saturating_sub(now), self.ready[n].saturating_sub(now)]
    }
}
/// The ticks the server counts in a dungeon, ours elsewhere.
fn clock(w: &World) -> u64 {
    if w.dungeon { w.beat } else { w.ticks }
}
pub fn hear(w: &mut World, host: &dyn ClientHost, what: &What) {
    match what {
        What::Said(_, said) if on("invincible") && (w.dungeon || !is("invincible.dungeons")) => {
            let Some(n) = saved(said) else { return };
            let now = clock(w);
            let worn = (n == 1).then(|| host.local_equipment(EquipmentSlot::Head)).flatten();
            let own = worn.and_then(|stack| item::lines(host, &stack).iter().rev().find_map(|l| plain(l).strip_prefix("Cooldown: ")?.strip_suffix('s')?.parse().ok()));
            let whole = own.unwrap_or(TIMES[n].1) * 20;
            let gear = &mut w.all.gear;
            (gear.ends[n], gear.ready[n], gear.whole[n]) = (now + TIMES[n].0, now + whole, whole);
            let used = gear.ready.iter().filter(|r| **r > now).count();
            if is("invincible.tell") {
                w.out.party(&format!("{} Procced! ({used}/3)", NAMES[n]));
            }
            if is("invincible.alert") {
                w.out.title(NAMES[n], "", 1.0);
                w.out.sound("minecraft:block.note_block.pling", 1.0, 1.0);
            }
        }
        What::Tick => {
            let now = clock(w);
            for (n, left) in LEFT.iter().enumerate() {
                let gear = &w.all.gear;
                left.store((gear.ready[n].saturating_sub(now) * 1000).checked_div(gear.whole[n]).unwrap_or(0) as u32, Relaxed);
            }
        }
        What::Left => {
            w.all.gear = Gear::default();
            LEFT.iter().for_each(|l| l.store(0, Relaxed));
        }
        _ => {}
    }
}
/// Over an item, in a menu or the hotbar.
pub fn over_item(stack: &ItemStack, [x, y]: [f32; 2], draw: &mut dyn DrawContext) {
    if LEFT.iter().all(|l| l.load(Relaxed) == 0) || !on("invincible") || !is("invincible.slot") {
        return;
    }
    let id = item::id(stack);
    let Some(n) = MASKS.iter().position(|m| m.contains(&id.as_str())) else { return };
    let left = LEFT[n].load(Relaxed) as f32 / 1000.0;
    if left <= 0.0 {
        return;
    }
    let tint = argb("invincible.cover");
    if is("invincible.bar") {
        draw.fill([x + 2.0, y + 13.0, 12.0, 2.0], 0xFF00_0000);
        draw.fill([x + 2.0, y + 13.0, (12.0 * left).ceil(), 1.0], tint);
    } else {
        let from = ((1.0 - left) * 16.0).floor();
        draw.fill([x, y + from, 16.0, 16.0 - from], tint);
    }
}

pub const HUDS: &[Element] = &[
    element("invincible", "Invincibility Timer", [10.0, 260.0], || on("invincible"), masks),
];
fn skull(host: &dyn ClientHost, n: usize) -> Option<&'static ItemStack> {
    static ALL: [OnceLock<Option<ItemStack>>; 3] = [const { OnceLock::new() }; 3];
    ALL[n].get_or_init(|| item::head(host, SKINS[n])).as_ref()
}
fn masks(pen: &mut Pen, w: &World, sample: bool) -> Option<[f32; 2]> {
    if !sample && (is("invincible.dungeons") && !w.dungeon || is("invincible.boss") && !w.boss) {
        return None;
    }
    let (gear, now) = (&w.all.gear, clock(w));
    let (mut y, mut wide) = (0.0, 0.0_f32);
    for n in 0..3 {
        let [active, cooling] = gear.left(n, now);
        let shown = match choice("invincible.when") {
            0 => true,
            1 => active > 0 || cooling > 0,
            2 => active > 0,
            _ => cooling > 0,
        };
        if !sample && !(shown && ticked("invincible.items", n)) {
            continue;
        }
        if let Some(stack) = skull(pen.host, n) {
            pen.item(stack, [0.0, y - 1.0], 16.0);
        }
        if MASKS.get(n).is_some_and(|m| m.contains(&w.worn[0].as_str())) {
            pen.rect([14.0, y + 3.0, 1.0, 9.0], argb("invincible.worn"));
        }
        let seconds = |ticks: u64| format!("{}s", cut(ticks as f64 / 20.0, 2));
        let (text, tint) = if active > 0 { (seconds(active), 0xFFFF_AA00) } else if cooling > 0 { (seconds(cooling), 0xFFFF_5555) } else { ("✔".into(), 0xFF55_FF55) };
        pen.text(&text, [16.0, y + 3.0], tint);
        wide = wide.max(16.0 + pen.width(&text));
        y += 14.0;
    }
    (y > 0.0).then_some([wide, y])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{Fake, alone, drawn};

    #[test]
    fn a_mask_saves_and_cools_down() {
        let _alone = alone();
        assert_eq!(saved("Your ⚚ Bonzo's Mask saved your life!"), Some(1));
        assert_eq!(saved("Your Bonzo's Mask saved your life!"), Some(1));
        assert_eq!(saved("Your friend's Bonzo's Mask saved your life!"), None);
        let (mut w, host) = (World::default(), Fake::default());
        w.dungeon = true;
        hear(&mut w, &host, &What::Said(String::new(), "Your Phoenix Pet saved you from certain death!".into()));
        assert_eq!(w.all.gear.left(2, 0), [80, 1200]);
        assert!(w.out.title.is_some());
        w.beat = 100;
        assert_eq!(w.all.gear.left(2, w.beat), [0, 1100]);
        let log = drawn([960.0, 540.0], &host, |pen| assert!(masks(pen, &w, false).is_some()));
        assert!(log.contains("55"), "{log}");
    }
}
