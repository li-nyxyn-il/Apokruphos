//! Supplies, equipment and using items.

use super::*;

impl World {
    /// How many of `item_type` the party carries.
    pub(super) fn party_holding(&self, item_type: ItemType) -> u32 {
        self.people
            .iter()
            .filter(|person| person.in_party)
            .filter_map(|person| person.sheet.as_ref())
            .fold(0, |sum, sheet| sum.saturating_add(sheet.holding(item_type)))
    }

    /// Spends `count` of `item_type` from the party. False, and nothing is
    /// taken, when the party does not carry that many. A count of zero spends
    /// nothing and succeeds. Each item taken is consumed: its consumed
    /// effects fire on the person who carried it. Worn items are not spent.
    pub(super) fn party_spends(&mut self, item_type: ItemType, count: u32) -> (bool, Vec<Event>) {
        if count == 0 {
            return (true, Vec::new());
        }
        if self.party_holding(item_type) < count {
            return (false, Vec::new());
        }
        let mut left = count;
        let mut events = Vec::new();
        for index in 0..self.people.len() {
            if !self.people[index].in_party || left == 0 {
                continue;
            }
            if self.people[index].sheet.is_none() {
                continue;
            }
            while left > 0 {
                let taken = {
                    let sheet = self.people[index]
                        .sheet
                        .as_mut()
                        .expect("the sheet was checked");
                    match sheet.take_one(item_type) {
                        Some(item) => item,
                        None => break,
                    }
                };
                left -= 1;
                events.extend(self.fire_consumed(index, &taken));
            }
        }
        (left == 0, events)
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

    pub(super) fn equip(
        &mut self,
        name: String,
        slot: EquipSlot,
    ) -> Result<Vec<Event>, CommandError> {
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
        match item.slot {
            Some(fits) if fits == slot => {}
            _ => return Err(CommandError::DoesNotFit { item: name, slot }),
        }
        if sheet.equipped.iter().any(|worn| worn.slot == slot) {
            return Err(CommandError::SlotTaken(slot));
        }
        let sheet = self.people[index]
            .sheet
            .as_mut()
            .expect("the player sheet was checked");
        let item = sheet
            .take_named(&name)
            .expect("the pack was checked for this item");
        sheet.equipped.push(Equipped { slot, item });
        Ok(vec![Event::Equipped {
            person: PersonId(index as u32),
            item: name,
            slot,
        }])
    }

    pub(super) fn unequip(&mut self, slot: EquipSlot) -> Result<Vec<Event>, CommandError> {
        let index = self.player_index()?;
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
