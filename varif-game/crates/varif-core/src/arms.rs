//! Who carries which weapon.
//!
//! The weapons themselves are goods like any other, in `data/trade.ron`: an
//! item with an [`EffectPayload::Weapon`] that fits a hand. `data/arms.ron`
//! says who goes about with one. It is built into the game and never saved.
//!
//! Nobody's file has to list their weapon. Someone with no weapon in hand
//! takes up theirs when a fight with them begins, or when they first join
//! the party ([`World::take_up_arms`]), and from then on it is worn like
//! anything else: it is saved, seen and taken from their body. So people from
//! an old save, or whom nobody has armed, fight as someone of their calling
//! would.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::character::{EffectKind, EffectPayload, EquipSlot, Equipped, Item};
use crate::combat::{ActorKey, Weapon};
use crate::faction::{FactionId, RoleId};
use crate::ids::PersonId;
use crate::rng::{derive, DOMAIN_ARMS};
use crate::trade::trade_book;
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
    /// Keys of goods. One of them is drawn for each person.
    pub arms: Vec<String>,
}

/// The whole of `data/arms.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arms {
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
        }
        for line in &self.carried {
            let who = &line.who;
            if line.arms.is_empty() {
                problems.push(format!("{who:?} is given nothing to carry"));
            }
            for key in &line.arms {
                let good = trade_book().good(key);
                if good.and_then(|good| good.item.weapon()).is_none() {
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
                if good.is_some_and(|good| good.effects != item.effects) {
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

fn words_of(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

/// The good that is a weapon and has the name of `item`.
fn weapon_named(item: &Item) -> Option<&'static Item> {
    let good = trade_book().good_of(item)?;
    good.item.weapon().map(|_| &good.item)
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
        let draw = derive(
            self.game_seed(),
            DOMAIN_ARMS,
            &[ActorKey::person(&person.key).0],
        );
        let nth = draw.checked_rem(line.arms.len() as u64)?;
        Some(trade_book().good(&line.arms[nth as usize])?.item.clone())
    }

    /// Puts their usual weapon in the hand of someone who has none in
    /// either, if that hand is free.
    pub(crate) fn take_up_arms(&mut self, id: PersonId) {
        let armed = |sheet: &crate::Character| {
            let mut held = HANDS.iter().filter_map(|hand| sheet.in_slot(*hand));
            held.any(|item| item.weapon().is_some())
        };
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

    /// The Trail Staff and Trail Knife of a save from before weapons had
    /// numbers get theirs.
    pub(crate) fn give_old_weapons_their_numbers(&mut self) {
        for sheet in self.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
            let worn = sheet.equipped.iter_mut().map(|worn| &mut worn.item);
            for item in sheet.inventory.iter_mut().chain(worn) {
                if !item.effects.is_empty() {
                    continue;
                }
                if let Some(good) = weapon_named(item) {
                    item.effects = good.effects.clone();
                }
            }
        }
    }
}
