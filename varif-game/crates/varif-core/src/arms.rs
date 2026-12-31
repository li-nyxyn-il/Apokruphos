//! Who carries which weapon, and how weapons wear.
//!
//! The weapons themselves are goods like any other, in `data/trade.ron`: an
//! item with an [`EffectPayload::Weapon`] that fits a hand. Those that share
//! an [`arm`](crate::trade::Good::arm) are the tiers of one kind, told apart
//! by their [`Rarity`]: the rarer hits harder, lasts longer and costs more.
//! `data/arms.ron` says who goes about with which kind and how rarely it is a
//! good one. It is built into the game and never saved.
//!
//! Every hit a weapon lands takes one off its [`Item::durability`]. At none
//! it is worn out: it stays in the hand but does half the damage
//! ([`Weapon::worn_out`]), and no merchant wants it.
//!
//! Nobody's file has to list their weapon. Someone with no weapon in hand
//! takes up theirs when a fight with them begins, or when they first join
//! the party ([`World::take_up_arms`]), and from then on it is worn like
//! anything else: it is saved, seen and taken from their body. So people from
//! an old save, or whom nobody has armed, fight as someone of their calling
//! would.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::character::{EffectKind, EffectPayload, EquipSlot, Equipped, Item, Rarity};
use crate::combat::{ActiveFight, ActorKey, Weapon};
use crate::faction::{FactionId, RoleId};
use crate::ids::PersonId;
use crate::rng::{derive, DOMAIN_ARMS};
use crate::trade::{trade_book, Good};
use crate::world::World;

/// The file, beside `trade.ron` in the data folder.
pub const ARMS_FILE: &str = "arms.ron";

/// The hands, in the order a fighter looks for a weapon in them.
pub const HANDS: [EquipSlot; 2] = [EquipSlot::MainHand, EquipSlot::OffHand];

/// Whom a line of `data/arms.ron` is about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Who {
    /// Members of this faction, by their primary one.
    Faction(FactionId),
    /// Holders of this office in any faction they belong to.
    Role(RoleId),
    /// Anyone with one of these whole words, in lower case, in their title
    /// or background.
    Words(Vec<String>),
}

/// One line of `data/arms.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Carried {
    pub who: Who,
    /// Kinds of weapon ([`Good::arm`]). One of them is drawn for each person.
    pub arms: Vec<String>,
    /// How rare theirs is, when it is not as [`Arms::tiers`] has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tiers: Option<Tiers>,
}

/// How many times in 100 a weapon someone carries is of each rarity.
pub type Tiers = BTreeMap<Rarity, u32>;

/// Every weapon of this kind, the commonest first.
pub fn tiers_of(kind: &str) -> Vec<&'static Good> {
    let goods = trade_book().goods.iter();
    let mut tiers: Vec<_> = goods
        .filter(|good| good.arm.as_deref() == Some(kind))
        .collect();
    tiers.sort_by_key(|good| good.item.rarity);
    tiers
}

/// The whole of `data/arms.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arms {
    pub tiers: Tiers,
    /// The first line that fits a person is theirs.
    pub carried: Vec<Carried>,
}

/// The game's own [`Arms`].
pub fn arms() -> &'static Arms {
    static ARMS: OnceLock<Arms> = OnceLock::new();
    ARMS.get_or_init(|| {
        Arms::parse(include_str!("../../../data/arms.ron"))
            .expect("data/arms.ron is checked by the tests")
    })
}

impl Arms {
    pub fn parse(text: &str) -> Result<Arms, String> {
        ron::from_str(text).map_err(|e| e.to_string())
    }

    /// What is wrong with the data, for `check-data`: lines that arm nobody
    /// or name something that is no weapon, weapons that cannot be used, and
    /// people in `world` whose weapon differs from the good of its name.
    pub fn problems(&self, world: &World) -> Vec<String> {
        let mut problems = Vec::new();
        for good in &trade_book().goods {
            let Some(weapon) = good.item.weapon() else {
                continue;
            };
            let key = &good.key;
            if !good.item.slot.is_some_and(|slot| HANDS.contains(&slot)) {
                problems.push(format!("the weapon \"{key}\" fits no hand"));
            }
            if weapon.min == 0 || weapon.min > weapon.max {
                problems.push(format!("the weapon \"{key}\" has no such damage"));
            }
            if let Some(kind) = &good.arm {
                let same = tiers_of(kind);
                let next = same
                    .iter()
                    .find(|other| other.key != *key && other.item.rarity >= good.item.rarity);
                if let Some(next) = next {
                    let better = |of: fn(&Item) -> u32| of(&next.item) > of(&good.item);
                    let harder = |item: &Item| item.weapon().map_or(0, |w| w.min + w.max);
                    if !(better(harder) && better(|i| i.durability) && better(|i| i.value)) {
                        problems.push(format!(
                            "\"{}\" is no better than \"{key}\", which is not as rare",
                            next.key
                        ));
                    }
                }
            }
        }
        let shares = self.carried.iter().filter_map(|line| line.tiers.as_ref());
        for tiers in shares.chain([&self.tiers]) {
            if tiers.values().sum::<u32>() != 100 {
                problems.push(format!("{tiers:?} does not come to 100"));
            }
        }
        for line in &self.carried {
            let who = &line.who;
            if line.arms.is_empty() {
                problems.push(format!("{who:?} is given nothing to carry"));
            }
            for key in &line.arms {
                if !tiers_of(key)
                    .iter()
                    .any(|good| good.item.weapon().is_some())
                {
                    problems.push(format!("{who:?} carries \"{key}\", which is no weapon"));
                }
            }
            match who {
                Who::Faction(id) if world.faction(id).is_none() => {
                    problems.push(format!("there is no faction \"{}\"", id.key()));
                }
                Who::Words(words) => {
                    let whole = |w: &String| words_of(w).eq([w.as_str()]) && *w == w.to_lowercase();
                    for word in words.iter().filter(|word| !whole(word)) {
                        problems.push(format!("\"{word}\" is not one word in lower case"));
                    }
                }
                _ => {}
            }
        }
        for person in &world.people {
            let Some(sheet) = &person.sheet else {
                continue;
            };
            let worn = sheet.equipped.iter().map(|worn| &worn.item);
            for item in sheet.inventory.iter().chain(worn) {
                let good = weapon_named(item);
                let same = |good: &Item| {
                    Item {
                        count: item.count,
                        ..good.clone()
                    } == *item
                };
                if good.is_some_and(|good| !same(good)) {
                    problems.push(format!(
                        "the {} of \"{}\" is not the one in trade.ron",
                        item.name, person.key
                    ));
                }
            }
        }
        problems
    }
}

/// What the weapons that went when the tiers came were called, and what each
/// is now.
const OLD_NAMES: [(&str, &str); 5] = [
    ("Hatchet", "Crude Axe"),
    ("Hunting Spear", "Crude Spear"),
    ("War Spear", "Spear"),
    ("Hunting Bow", "Short Bow"),
    ("War Bow", "Long Bow"),
];

fn words_of(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

/// The good that is a weapon and has the name of `item`.
fn weapon_named(item: &Item) -> Option<&'static Item> {
    let good = trade_book().good_of(item)?;
    good.item.weapon().map(|_| &good.item)
}

impl crate::Character {
    /// The weapon they fight with: the one in the main hand, else the one in
    /// the other.
    pub fn held_weapon(&self) -> Option<&Item> {
        let mut held = HANDS.iter().filter_map(|hand| self.in_slot(*hand));
        held.find(|item| item.weapon().is_some())
    }
}

impl Item {
    /// Its numbers in a fight, when it is a weapon.
    pub fn weapon(&self) -> Option<Weapon> {
        self.effects
            .iter()
            .find_map(|effect| match (&effect.kind, &effect.payload) {
                (EffectKind::Equipment, EffectPayload::Weapon(weapon)) => Some(*weapon),
                _ => None,
            })
            .map(|weapon| match self.durability {
                0 => weapon.worn_out(),
                _ => weapon,
            })
    }

    /// The hits it can still land before it is worn out and how many it
    /// could when it was new, when it is a weapon that wears.
    pub fn condition(&self) -> Option<(u32, u32)> {
        let full = weapon_named(self)?.durability;
        Some((self.durability.min(full), full))
    }

    /// What a screen says of it as a weapon: "Notable. Blade, 13 to 25
    /// damage, +10 to hit. 240 of 240 hits left". `None` for anything else.
    pub fn weapon_words(&self) -> Option<String> {
        let words = format!("{}. {}", self.rarity.name(), self.weapon()?.words());
        Some(match self.condition() {
            None => words,
            Some((0, _)) => format!("{words}. Worn out"),
            Some((left, full)) => format!("{words}. {left} of {full} hits left"),
        })
    }
}

impl World {
    /// The weapon someone of this person's calling goes about with. The same
    /// for the same person in the same game, however often it is asked.
    fn usual_arms(&self, id: PersonId) -> Option<Item> {
        let person = self.person(id)?;
        let sheet = person.sheet.as_ref()?;
        let words = format!("{} {}", person.title, sheet.background).to_lowercase();
        let fits = |who: &Who| match who {
            Who::Faction(faction) => sheet.primary == *faction,
            Who::Role(role) => std::iter::once(&sheet.primary)
                .chain(&sheet.secondary)
                .any(|faction| self.has_role(id, faction, role)),
            Who::Words(any) => words_of(&words).any(|word| any.iter().any(|w| w == word)),
        };
        let line = arms().carried.iter().find(|line| fits(&line.who))?;
        let who = ActorKey::person(&person.key).0;
        let draw =
            |keys: &[u64], of: u64| derive(self.game_seed(), DOMAIN_ARMS, keys).checked_rem(of);
        let nth = draw(&[who], line.arms.len() as u64)?;
        let goods = tiers_of(&line.arms[nth as usize]);
        let tiers = line.tiers.as_ref().unwrap_or(&arms().tiers);
        let mut nth = draw(&[who, 1], tiers.values().copied().map(u64::from).sum())?;
        let rarity = tiers.iter().find_map(|(rarity, share)| {
            let share = u64::from(*share);
            if nth < share {
                return Some(*rarity);
            }
            nth -= share;
            None
        })?;
        // The best there is that is no rarer than that.
        let good = goods.iter().rev().find(|good| good.item.rarity <= rarity);
        Some(good.or(goods.first())?.item.clone())
    }

    /// Puts their usual weapon in the hand of someone who has none in
    /// either, if that hand is free.
    pub(crate) fn take_up_arms(&mut self, id: PersonId) {
        let armed = |sheet: &crate::Character| sheet.held_weapon().is_some();
        let sheet = self.person(id).and_then(|person| person.sheet.as_ref());
        if sheet.is_none_or(armed) {
            return;
        }
        let Some(item) = self.usual_arms(id) else {
            return;
        };
        let (Some(slot), Some(sheet)) = (item.slot, self.people[id.index()].sheet.as_mut()) else {
            return;
        };
        if sheet.in_slot(slot).is_none() {
            sheet.equipped.push(Equipped { slot, item });
        }
    }

    /// Writes what is left of the weapon each fighter in `fight` holds to
    /// the item in their hand.
    pub(crate) fn wear_weapons(&mut self, active: &ActiveFight) {
        for fighter in active.fight.fighters.values() {
            let (Some(left), Some(id)) = (fighter.weapon_left, active.person_of(fighter.key))
            else {
                continue;
            };
            let Some(sheet) = self.people[id.index()].sheet.as_mut() else {
                continue;
            };
            let held = HANDS.iter().find_map(|hand| {
                let of = |worn: &Equipped| worn.slot == *hand && worn.item.weapon().is_some();
                sheet.equipped.iter().position(of)
            });
            if let Some(held) = held {
                sheet.equipped[held].item.durability = left;
            }
        }
    }

    /// Weapons in a save from before they had tiers become today's, unworn:
    /// the five that were only ever stand-ins as the nearest of the new.
    pub(crate) fn renew_old_weapons(&mut self) {
        if std::mem::replace(&mut self.weapons_wear, true) {
            return;
        }
        let sheets = self.people.iter_mut().filter_map(|p| p.sheet.as_mut());
        let held = sheets.flat_map(|sheet| {
            let worn = sheet.equipped.iter_mut().map(|worn| &mut worn.item);
            sheet.inventory.iter_mut().chain(worn)
        });
        let cargo = self.wagons.iter_mut().flat_map(|wagon| &mut wagon.cargo);
        let stores = self
            .standing_camp
            .iter_mut()
            .flat_map(|camp| &mut camp.stores);
        let taken = self.captivity.iter_mut().flat_map(|held| &mut held.taken);
        let taken = taken.map(|taken| &mut taken.item);
        for item in held.chain(cargo).chain(stores).chain(taken) {
            let now = OLD_NAMES.iter().find(|(old, _)| *old == item.name);
            if let Some((_, now)) = now {
                item.name = now.to_string();
            }
            if let Some(good) = weapon_named(item) {
                *item = Item {
                    count: item.count,
                    ..good.clone()
                };
            }
        }
    }
}
