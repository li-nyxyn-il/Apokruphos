//! Supplies, equipment and using items.

use super::*;
use std::collections::BTreeSet;

use crate::character::fewest_coins;
use crate::provisions::Portion;
use crate::trade::Good;
use crate::{HORSE, OX};

/// One line of what the party's packs hold ([`World::party_pack`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packed {
    pub name: String,
    pub count: u32,
    /// What all of them weigh together.
    pub load: u32,
    /// They have a part in a story, and can be neither sold nor dropped.
    pub story: bool,
    /// Where one of them can be worn.
    pub slot: Option<EquipSlot>,
    /// What a screen says of the least worn, when they are weapons
    /// ([`Item::weapon_words`]).
    pub weapon: Option<String>,
}

impl World {
    /// How many of `item_type` the party carries.
    pub fn party_holding(&self, item_type: ItemType) -> u32 {
        self.people
            .iter()
            .filter(|person| person.in_party)
            .filter_map(|person| person.sheet.as_ref())
            .fold(0, |sum, sheet| sum.saturating_add(sheet.holding(item_type)))
    }

    /// Spends up to `need` of `item_type` from the party's packs, and shares
    /// it out among `users`, one each, those worst hurt first. What is spent
    /// is consumed: its consumed effects fire on whoever it went to. For
    /// anyone but the player, that is told only when it did something. Worn
    /// items are not spent.
    pub(super) fn party_spends(
        &mut self,
        item_type: ItemType,
        need: u32,
        users: &[PersonId],
    ) -> (Portion, Vec<Event>) {
        let share = Portion::of(self.party_holding(item_type), need);
        let mut left = share.had;
        let mut spent = Vec::new();
        for person in self.people.iter_mut().filter(|person| person.in_party) {
            let Some(sheet) = person.sheet.as_mut() else {
                continue;
            };
            while let Some(items) = sheet.take_up_to(item_type, left) {
                left -= items.count;
                spent.push(items);
            }
        }
        (share, self.use_up(&spent, users))
    }

    /// Shares `spent` out among `users`, one each, those worst hurt first,
    /// and what it does to them is done.
    pub(crate) fn use_up(&mut self, spent: &[Item], users: &[PersonId]) -> Vec<Event> {
        let mut users = users.to_vec();
        let health = |world: &World, id: &PersonId| {
            let sheet = world.people[id.index()].sheet.as_ref();
            sheet.map_or(u32::MAX, |sheet| sheet.health)
        };
        users.sort_by_key(|id| health(self, id));
        let mut users = users.into_iter();
        let mut events = Vec::new();
        for item in spent {
            for user in users.by_ref().take(item.count as usize) {
                let index = user.index();
                let before = self.people[index].sheet.clone();
                let fired = self.fire_consumed(index, item);
                if self.people[index].is_player() || self.people[index].sheet != before {
                    events.extend(fired);
                }
            }
        }
        events
    }

    /// How many items like this are in the party's packs. Worn items are not
    /// counted.
    pub(crate) fn party_carries(&self, wanted: impl Fn(&Item) -> bool) -> u32 {
        self.party()
            .filter_map(|person| person.sheet.as_ref())
            .flat_map(|sheet| &sheet.inventory)
            .filter(|item| wanted(item))
            .fold(0, |sum, item| sum.saturating_add(item.count))
    }

    /// Takes `count` items like this out of the party's packs, the player's
    /// first. Nothing they do when spent happens. The caller has checked
    /// that they are there ([`World::party_carries`]). Returns what it took.
    pub(crate) fn take_from_party(
        &mut self,
        count: u32,
        wanted: impl Fn(&Item) -> bool,
    ) -> Vec<Item> {
        let mut left = count;
        let mut items = Vec::new();
        let mut party: Vec<_> = self.people.iter_mut().filter(|p| p.in_party).collect();
        party.sort_by_key(|person| !person.is_player());
        for sheet in party.into_iter().filter_map(|p| p.sheet.as_mut()) {
            for item in sheet.inventory.iter_mut().filter(|item| wanted(item)) {
                let taken = item.count.min(left);
                if taken == 0 {
                    continue;
                }
                items.push(Item {
                    count: taken,
                    ..item.clone()
                });
                item.count -= taken;
                left -= taken;
            }
            sheet.inventory.retain(|item| item.count > 0);
        }
        debug_assert_eq!(left, 0, "the packs were checked");
        items
    }

    /// How worn what is like this in the party's packs is, from the most
    /// worn, each once.
    fn wear_of(&self, wanted: impl Fn(&Item) -> bool) -> BTreeSet<u32> {
        let sheets = self.party().filter_map(|person| person.sheet.as_ref());
        let items = sheets.flat_map(|sheet| &sheet.inventory);
        let wanted = items.filter(|item| wanted(item));
        wanted.map(|item| item.durability).collect()
    }

    /// The share of its price that the most worn weapon of the party's like
    /// this still brings, as what is left of it and what it had when new.
    /// Anything that does not wear brings it all.
    pub(super) fn worst_condition(&self, good: &Good) -> (u32, u32) {
        let full = good.item.durability.max(1);
        match good.item.weapon() {
            None => (1, 1),
            Some(_) => {
                let left = self.wear_of(|item| good.is(item)).first().copied();
                (left.unwrap_or(full).min(full), full)
            }
        }
    }

    /// [`World::take_from_party`], the most worn first.
    pub(super) fn take_worn_first(
        &mut self,
        count: u32,
        wanted: impl Fn(&Item) -> bool,
    ) -> Vec<Item> {
        let wear = self.wear_of(&wanted);
        self.take_by_wear(count, wear.into_iter(), wanted)
    }

    /// [`World::take_from_party`], the soundest first.
    pub(super) fn take_worn_last(
        &mut self,
        count: u32,
        wanted: impl Fn(&Item) -> bool,
    ) -> Vec<Item> {
        let wear = self.wear_of(&wanted);
        self.take_by_wear(count, wear.into_iter().rev(), wanted)
    }

    fn take_by_wear(
        &mut self,
        mut count: u32,
        wear: impl Iterator<Item = u32>,
        wanted: impl Fn(&Item) -> bool,
    ) -> Vec<Item> {
        let mut taken = Vec::new();
        for wear in wear {
            let alike = |item: &Item| item.durability == wear && wanted(item);
            let some = self.party_carries(alike).min(count);
            taken.extend(self.take_from_party(some, alike));
            count -= some;
        }
        taken
    }

    /// Leaves `count` of the item called `name` behind: [`Command::Drop`].
    pub(super) fn drop_item(
        &mut self,
        name: String,
        count: u32,
    ) -> Result<Vec<Event>, CommandError> {
        let name = name.trim().to_string();
        let named = |item: &Item| item.name == name;
        let spare = |item: &Item| named(item) && !item.story;
        if count == 0 {
            return Err(CommandError::NotCarrying(name));
        }
        let spares = self.party_carries(spare);
        if spares < count {
            // An animal goes by its own name.
            if spares == 0 && count == 1 {
                if let Some(events) = self.turn_loose(&name) {
                    return Ok(events);
                }
            }
            return Err(if self.party_carries(named) > spares {
                CommandError::PartOfAStory(name)
            } else {
                CommandError::NotCarrying(name)
            });
        }
        let dropped = self.take_worn_first(count, spare);
        let in_wagon = self.put_in_wagon(dropped);
        Ok(vec![Event::Dropped {
            item: name,
            count,
            in_wagon,
        }])
    }

    /// Lets the party's living animal called `name` go for good.
    fn turn_loose(&mut self, name: &str) -> Option<Vec<Event>> {
        let mut ours = self
            .party_animals(HORSE)
            .chain(self.party_animals(OX))
            .filter(|animal| animal.name == name);
        let animal = ours.next()?.clone();
        drop(ours);
        self.animals.retain(|other| *other != animal);
        let mut events = vec![Event::TurnedLoose {
            name: animal.name,
            mob: animal.mob,
        }];
        events.extend(self.settle_animals());
        Some(events)
    }

    /// Everything in the party's packs but coins, each kind on one line.
    pub fn party_pack(&self) -> Vec<Packed> {
        let mut pack: Vec<Packed> = Vec::new();
        let carried = self
            .party()
            .filter_map(|person| person.sheet.as_ref())
            .flat_map(|sheet| &sheet.inventory)
            .filter(|item| item.item_type.coin_value().is_none());
        // How sound the weapon is that each line speaks of.
        let mut soundest: Vec<u32> = Vec::new();
        for item in carried {
            match pack
                .iter_mut()
                .zip(&mut soundest)
                .find(|(line, _)| line.name == item.name && line.story == item.story)
            {
                Some((line, soundest)) => {
                    line.count = line.count.saturating_add(item.count);
                    line.load = line.load.saturating_add(item.load());
                    if item.durability > *soundest {
                        *soundest = item.durability;
                        line.weapon = item.weapon_words();
                    }
                }
                None => {
                    soundest.push(item.durability);
                    pack.push(Packed {
                        name: item.name.clone(),
                        count: item.count,
                        load: item.load(),
                        story: item.story,
                        slot: item.slot,
                        weapon: item.weapon_words(),
                    })
                }
            }
        }
        pack
    }

    /// What everything in the party's packs weighs. What they wear is not
    /// counted, and neither are coins and story items ([`Item::load`]). The
    /// dead it carries are ([`crate::burial`]).
    pub fn party_load(&self) -> u32 {
        self.party()
            .filter_map(|person| person.sheet.as_ref())
            .flat_map(|sheet| &sheet.inventory)
            .fold(self.dead_load(), |sum, item| {
                sum.saturating_add(item.load())
            })
    }

    /// What the whole party's coins are worth together, in copper. Stops at
    /// [`u32::MAX`].
    pub fn party_purse(&self) -> u32 {
        self.people
            .iter()
            .filter(|person| person.in_party)
            .filter_map(|person| person.sheet.as_ref())
            .fold(0, |sum, sheet| sum.saturating_add(sheet.purse()))
    }

    /// Pays `copper` worth of the party's coins, smallest coins first. False,
    /// and nothing is taken, when the party's purse is worth less. When a coin
    /// is worth more than is still owed, whoever paid it gets the change, in
    /// the fewest coins. Each coin spent is consumed, as in
    /// [`World::party_spends`].
    pub(crate) fn party_pays(&mut self, copper: u32) -> (bool, Vec<Event>) {
        if self.party_purse() < copper {
            return (false, Vec::new());
        }
        let mut owed = copper;
        let mut events = Vec::new();
        for coin in ItemType::COINS {
            let worth = coin.coin_value().expect("every coin has a value");
            for index in 0..self.people.len() {
                if !self.people[index].in_party {
                    continue;
                }
                while owed > 0 {
                    let Some(paid) = self.people[index]
                        .sheet
                        .as_mut()
                        .and_then(|sheet| sheet.take_up_to(coin, owed.div_ceil(worth)))
                    else {
                        break;
                    };
                    // Only the last coin can be worth more than is owed.
                    let full = owed / worth;
                    if paid.count > full {
                        let change = worth - owed % worth;
                        owed = 0;
                        self.give_change(index, change);
                    } else {
                        owed -= paid.count * worth;
                    }
                    if paid.effects.iter().any(|e| e.kind == EffectKind::Consumed) {
                        for _ in 0..paid.count {
                            events.extend(self.fire_consumed(index, &paid));
                        }
                    }
                }
            }
        }
        debug_assert_eq!(owed, 0, "the purse was checked");
        (true, events)
    }

    /// Puts `copper` worth of coins in the pack of the person at `index`, in
    /// the fewest coins.
    pub(super) fn give_change(&mut self, index: usize, copper: u32) {
        let Some(sheet) = self.people[index].sheet.as_mut() else {
            return;
        };
        for (coin, count) in fewest_coins(copper) {
            sheet.carry(Item::supply(coin, count));
        }
    }

    /// Fires the consumed effects of one item on the person at `index`. A
    /// reveal the world refuses reveals nothing: the item is already spent.
    pub(super) fn fire_consumed(&mut self, index: usize, item: &Item) -> Vec<Event> {
        let payloads: Vec<EffectPayload> = item
            .effects
            .iter()
            .filter(|effect| effect.kind == EffectKind::Consumed)
            .map(|effect| effect.payload.clone())
            .collect();
        let mut events = Vec::new();
        if self.people[index].sheet.is_none() {
            return events;
        }
        for payload in payloads {
            let learned = self.fire(index, &item.name, &payload).unwrap_or_default();
            events.push(Event::EffectFired {
                person: PersonId(index as u32),
                item: item.name.clone(),
                kind: EffectKind::Consumed,
                payload,
            });
            events.extend(learned);
        }
        events
    }

    /// Fires one used or consumed payload of the item called `name` on the
    /// person at `index`. A reveal teaches the player; anything else changes
    /// the sheet.
    pub(super) fn fire(
        &mut self,
        index: usize,
        name: &str,
        payload: &EffectPayload,
    ) -> Result<Vec<Event>, CommandError> {
        if let EffectPayload::Reveal(knowledge) = payload {
            let source = RevealSource::Item {
                item: name.to_string(),
            };
            return self.learn(knowledge, source);
        }
        if let Some(sheet) = self.people[index].sheet.as_mut() {
            sheet.apply_instant(payload.clone());
        }
        Ok(vec![])
    }

    pub(super) fn player_index(&self) -> Result<usize, CommandError> {
        self.people
            .iter()
            .position(|person| person.is_player())
            .ok_or(CommandError::NoPlayer)
    }

    /// The one of the party who puts something on or takes it off: `who`,
    /// or the player.
    fn wearer(&self, who: Option<PersonId>) -> Result<usize, CommandError> {
        let Some(id) = who else {
            return self.player_index();
        };
        let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
        if !person.in_party || person.dead {
            return Err(CommandError::NotInParty(id));
        }
        Ok(id.index())
    }

    pub(crate) fn equip(
        &mut self,
        name: String,
        slot: EquipSlot,
        who: Option<PersonId>,
    ) -> Result<Vec<Event>, CommandError> {
        let index = self.wearer(who)?;
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err(CommandError::NotCarrying(name));
        }
        let fits = self
            .party()
            .filter_map(|person| person.sheet.as_ref())
            .flat_map(|sheet| &sheet.inventory)
            .find(|item| item.name == name)
            .map(|item| item.slot);
        match fits {
            None => return Err(CommandError::NotCarrying(name)),
            Some(Some(fits)) if fits == slot => {}
            Some(_) => return Err(CommandError::DoesNotFit { item: name, slot }),
        }
        let sheet = self.people[index].sheet.as_ref();
        if sheet.ok_or(CommandError::NoPlayer)?.in_slot(slot).is_some() {
            return Err(CommandError::SlotTaken(slot));
        }
        let item = self
            .take_worn_last(1, |item| item.name == name)
            .pop()
            .expect("the packs were checked for this item");
        let sheet = self.people[index].sheet.as_mut();
        let sheet = sheet.expect("the sheet was checked");
        sheet.equipped.push(Equipped { slot, item });
        Ok(vec![Event::Equipped {
            person: PersonId(index as u32),
            item: name,
            slot,
        }])
    }

    pub(crate) fn unequip(
        &mut self,
        slot: EquipSlot,
        who: Option<PersonId>,
    ) -> Result<Vec<Event>, CommandError> {
        let index = self.wearer(who)?;
        let sheet = self.people[index]
            .sheet
            .as_mut()
            .ok_or(CommandError::NoPlayer)?;
        let Some(pos) = sheet.equipped.iter().position(|worn| worn.slot == slot) else {
            return Err(CommandError::SlotEmpty(slot));
        };
        let worn = sheet.equipped.remove(pos);
        let name = worn.item.name.clone();
        sheet.carry(worn.item);
        Ok(vec![Event::Unequipped {
            person: PersonId(index as u32),
            item: name,
            slot,
        }])
    }

    pub(super) fn use_item(&mut self, name: String) -> Result<Vec<Event>, CommandError> {
        let index = self.player_index()?;
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err(CommandError::NotCarrying(name));
        }
        let sheet = self.people[index]
            .sheet
            .as_ref()
            .ok_or(CommandError::NoPlayer)?;
        let Some(item) = sheet.inventory.iter().find(|item| item.name == name) else {
            return Err(CommandError::NotCarrying(name));
        };
        let payloads: Vec<EffectPayload> = item
            .effects
            .iter()
            .filter(|effect| effect.kind == EffectKind::Use)
            .map(|effect| effect.payload.clone())
            .collect();
        // Every reveal is checked first, so a refused one fires nothing.
        for payload in &payloads {
            if let EffectPayload::Reveal(knowledge) = payload {
                knowledge.check()?;
            }
        }
        let person = PersonId(index as u32);
        let mut events = vec![Event::Used {
            person,
            item: name.clone(),
        }];
        for payload in payloads {
            let learned = self.fire(index, &name, &payload)?;
            events.push(Event::EffectFired {
                person,
                item: name.clone(),
                kind: EffectKind::Use,
                payload,
            });
            events.extend(learned);
        }
        Ok(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::Effect;

    /// The first leg with exactly these coins, by person key.
    fn with_coins(purses: &[(&str, &[(ItemType, u32)])]) -> World {
        let mut world = crate::load_world(crate::world_text!(
            include_str!("../../../../data/world/start.ron"),
            include_str!("../../../../data/world/regions.ron"),
            include_str!("../../../../data/world/places.ron"),
            include_str!("../../../../data/world/roads.ron"),
            include_str!("../../../../data/world/cast.ron"),
            include_str!("../../../../data/world/dialogue.ron"),
            include_str!("../../tests/fixtures/small_towns.ron"),
            include_str!("../../../../data/world/water.ron"),
        ))
        .unwrap();
        for person in &mut world.people {
            let Some(sheet) = person.sheet.as_mut() else {
                continue;
            };
            sheet
                .inventory
                .retain(|item| item.item_type.coin_value().is_none());
            for (_, coins) in purses.iter().filter(|(key, _)| *key == person.key) {
                for (coin, count) in *coins {
                    sheet.carry(Item::supply(*coin, *count));
                }
            }
        }
        world
    }

    /// Copper, silver, gold and white gold in `key`'s pack.
    fn coins(world: &World, key: &str) -> [u32; 4] {
        let person = world.people.iter().find(|p| p.key == key).unwrap();
        ItemType::COINS.map(|coin| person.sheet.as_ref().unwrap().holding(coin))
    }

    #[test]
    fn paying_nothing_takes_nothing() {
        let mut world = with_coins(&[]);
        let before = world.clone();
        assert_eq!(world.party_pays(0), (true, vec![]));
        assert_eq!(world, before);
    }

    #[test]
    fn the_smallest_coins_go_first() {
        let mut world = with_coins(&[(
            "pylgrym",
            &[
                (ItemType::Copper, 30),
                (ItemType::Silver, 5),
                (ItemType::Gold, 1),
            ],
        )]);
        assert!(world.party_pays(70).0);
        assert_eq!(coins(&world, "pylgrym"), [0, 3, 1, 0]);
    }

    #[test]
    fn change_comes_in_the_fewest_coins_to_whoever_broke_the_coin() {
        let mut world = with_coins(&[
            ("pylgrym", &[(ItemType::Copper, 3)]),
            ("donold", &[(ItemType::WhiteGold, 2)]),
        ]);
        assert!(world.party_pays(5).0);
        // 3 copper and a white gold, less 5: 1,598 back.
        assert_eq!(coins(&world, "pylgrym"), [0, 0, 0, 0]);
        assert_eq!(coins(&world, "donold"), [18, 9, 7, 1]);
        assert_eq!(world.party_purse(), 3_198);
    }

    #[test]
    fn every_payment_costs_exactly_its_price() {
        let purse: &[(ItemType, u32)] = &[
            (ItemType::Copper, 7),
            (ItemType::Silver, 3),
            (ItemType::Gold, 2),
            (ItemType::WhiteGold, 1),
        ];
        let whole = with_coins(&[("pylgrym", purse), ("donold", &purse[..2])]);
        let total = whole.party_purse();
        for price in 0..=total {
            let mut world = whole.clone();
            assert!(world.party_pays(price).0, "{price}");
            assert_eq!(world.party_purse(), total - price, "{price}");
        }
        let mut world = whole.clone();
        assert_eq!(world.party_pays(total + 1), (false, vec![]));
        assert_eq!(world, whole);
    }

    #[test]
    fn a_price_near_the_top_of_a_u32_is_paid_from_a_larger_purse() {
        let mut world = with_coins(&[(
            "pylgrym",
            &[(ItemType::Copper, 1), (ItemType::WhiteGold, u32::MAX)],
        )]);
        assert!(world.party_pays(u32::MAX).0);
        // After the copper, 4,294,967,294 is owed: 2,684,355 white gold, less
        // 706 in change.
        assert_eq!(coins(&world, "pylgrym"), [6, 5, 3, u32::MAX - 2_684_355]);
    }

    #[test]
    fn a_spent_coin_fires_its_consumed_effects_once_each() {
        let mut world = with_coins(&[("pylgrym", &[(ItemType::Copper, 3)])]);
        let index = world.player_index().unwrap();
        let sheet = world.people[index].sheet.as_mut().unwrap();
        let stack = sheet
            .inventory
            .iter_mut()
            .find(|item| item.item_type == ItemType::Copper)
            .unwrap();
        stack.effects.push(Effect {
            kind: EffectKind::Consumed,
            payload: EffectPayload::AddVitality { amount: 1 },
        });
        let (paid, events) = world.party_pays(2);
        assert!(paid);
        assert_eq!(events.len(), 2);
    }
}
