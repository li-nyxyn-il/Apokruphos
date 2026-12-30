//! Buying and selling ([`crate::trade`]).

use super::*;
use crate::mob::{mob, Animal};
use crate::stable::Wagon;
use crate::trade::{
    asking_price, is_coin, paying_price, regard_percent, trade_book, Good, Merchant, Offer,
    PackLine, PlacePrice, ShutWhy, StableGood, Stall, TradeView, Ware, DEAL_MINUTES, STALLS_OPEN,
    STALLS_SHUT,
};

/// What `animal` brings, when a sound one would bring `price`: less by the
/// share of its health it is short of.
fn hurt_price(price: u32, animal: &Animal) -> u32 {
    let full = mob(&animal.mob).map_or(1, |def| def.health.max(1));
    let left = animal.condition.health.min(full);
    (u64::from(price) * u64::from(left) / u64::from(full)) as u32
}

/// What a weapon worn to `condition` brings, when a new one would bring
/// `price`.
fn worn_price(price: u32, (left, full): (u32, u32)) -> u32 {
    (u64::from(price) * u64::from(left) / u64::from(full)) as u32
}

/// A merchant the party can trade with now.
struct OpenStall {
    /// The merchant, stocked for a company the size of the party's.
    merchant: Merchant,
    stall: Stall,
    place: String,
    /// Where their goods are from: the town a travelling merchant was in
    /// before this one, and otherwise this place. It sets what they ask.
    from: String,
    friendliness: u32,
}

impl OpenStall {
    /// What the merchant asks for one, and pays for one. An
    /// animal of the party's own brings less the worse it is hurt
    /// ([`hurt_price`]).
    fn prices(&self, good: &str) -> Option<(u32, u32)> {
        let book = trade_book();
        let base = book.good(good)?.base_price();
        let here = book.place_price(&self.place, good);
        let pays = match self.merchant.pays {
            None => paying_price(base, here, self.friendliness),
            // Half of twice the share.
            Some(share) => paying_price(
                base.saturating_mul(share) / 50,
                PlacePrice::Usual,
                self.friendliness,
            ),
        };
        let there = book.place_price(&self.from, good);
        Some((asking_price(base, there, self.friendliness), pays))
    }
}

impl World {
    /// Days from day 0 of year 0 to today.
    fn absolute_day(&self) -> u64 {
        self.absolute_hour() / u64::from(HOURS_PER_DAY)
    }

    /// The last town the person was in before the one they are in now, by
    /// their schedule. `None` for someone who never leaves. Towns they only
    /// pass through on the road do not count.
    fn town_before(&self, id: PersonId) -> Option<PlaceId> {
        let schedule = &self.person(id)?.schedule;
        let now = self.absolute_hour();
        let here = schedule.at(now)?.place;
        (1..=schedule.cycle_hours().min(now))
            .filter_map(|back| schedule.at(now - back))
            .find(|at| at.on_the_road.is_none() && at.place != here)
            .map(|at| at.place)
    }

    /// The merchant `id`, if the party could trade with them now, and why
    /// not otherwise: they must be near, willing to talk, and at an open
    /// stall.
    fn open_stall(&self, id: PersonId) -> Result<OpenStall, CommandError> {
        let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
        let book = trade_book();
        let merchant = book
            .merchant(&person.key)
            .ok_or(CommandError::NotAMerchant(id))?
            .stocked_for(self.mouths());
        let standing = self.standing(id).ok_or(CommandError::NotAnNpc)?;
        if !self.nearby_npcs().contains(&id) {
            return Err(CommandError::NotHere);
        }
        if !standing.will_talk() {
            return Err(CommandError::WillNotTrade(id));
        }
        let shut = |why| Err(CommandError::StallShut { person: id, why });
        let place = self
            .place(self.party_at)
            .ok_or(CommandError::UnknownPlace(self.party_at))?;
        let rest = place
            .region
            .as_ref()
            .and_then(|region| book.rest_day(region.key()));
        let keeps_hours = merchant.stall.is_some();
        if keeps_hours && rest == Some(self.date.weekday_name()) {
            return shut(ShutWhy::RestDay);
        }
        if keeps_hours && !(STALLS_OPEN..STALLS_SHUT).contains(&self.hour) {
            return shut(ShutWhy::Night);
        }
        let at_stall = self
            .current_site(id)
            .and_then(|(_, site)| place.site(site?))
            .is_some_and(|site| Some(&site.key) == merchant.stall.as_ref());
        // A follower's goods are the party's already.
        if (keeps_hours && !at_stall) || person.in_party {
            return shut(ShutWhy::AwayFromStall);
        }
        let day = self.absolute_day();
        let stall = match self.stalls.get(&id) {
            Some(stall) => stall.on(&merchant, day),
            None => Stall::full(&merchant, day),
        };
        Ok(OpenStall {
            merchant,
            stall,
            place: place.key.clone(),
            from: self
                .town_before(id)
                .and_then(|id| self.place(id))
                .map_or_else(|| place.key.clone(), |place| place.key.clone()),
            friendliness: standing.friendliness,
        })
    }

    /// What a trade screen shows for the merchant `id`, or why they will not
    /// trade now. Looking takes no time and changes nothing.
    pub fn trade_view(&self, id: PersonId) -> Result<TradeView, CommandError> {
        let open = self.open_stall(id)?;
        let book = trade_book();
        let wares = book
            .goods
            .iter()
            .filter_map(|good| {
                let full = *open.merchant.stock.get(&good.key)?;
                let left = open.stall.left(&good.key);
                (full > 0 || left > 0).then(|| Ware {
                    good: good.key.clone(),
                    label: good.label.clone(),
                    price: open.prices(&good.key).map_or(0, |(asks, _)| asks),
                    left,
                    here: book.place_price(&open.from, &good.key),
                })
            })
            .collect();
        let mut pack: Vec<PackLine> = Vec::new();
        let carried = self
            .party()
            .filter_map(|person| person.sheet.as_ref())
            .flat_map(|sheet| &sheet.inventory)
            .filter(|item| !is_coin(item));
        for item in carried {
            let offer = if item.story {
                Offer::NotForSale
            } else {
                let dealt_in = book
                    .good_of(item)
                    .filter(|good| open.merchant.stock.contains_key(&good.key));
                // All of one kind at the price of the most worn, which is the
                // first to go.
                let price = |good: &Good| {
                    let (_, pays) = open.prices(&good.key)?;
                    Some(worn_price(pays, self.worst_condition(good)))
                };
                match dealt_in.and_then(|good| Some((good, price(good)?))) {
                    None => Offer::DoesNotDealIn,
                    Some((_, 0)) => Offer::NotWorthACopper,
                    Some((good, price)) => Offer::Pays {
                        good: good.key.clone(),
                        price,
                    },
                }
            };
            match pack
                .iter_mut()
                .find(|line| line.name == item.name && line.offer == offer)
            {
                Some(line) => line.count = line.count.saturating_add(item.count),
                None => pack.push(PackLine {
                    name: item.name.clone(),
                    count: item.count,
                    offer,
                    packed: true,
                }),
            }
        }
        for good in book.goods.iter().filter(|good| good.stable.is_some()) {
            if !open.merchant.stock.contains_key(&good.key) {
                continue;
            }
            let (_, pays) = open.prices(&good.key).unwrap_or_default();
            let mut line = |name: String, count: u32, key: String, price: u32| {
                pack.push(PackLine {
                    name,
                    count,
                    offer: match price {
                        0 => Offer::NotWorthACopper,
                        _ => Offer::Pays { good: key, price },
                    },
                    packed: false,
                });
            };
            match good.stable.as_ref() {
                Some(StableGood::Animal(kind)) => {
                    for animal in self.party_animals(kind.as_str()) {
                        line(
                            format!("{} ({})", animal.name, good.label.to_lowercase()),
                            1,
                            format!("{}/{}", good.key, animal.name),
                            hurt_price(pays, animal),
                        );
                    }
                }
                Some(StableGood::Wagon) if self.wagons_at_hand() > 0 => {
                    line(
                        good.label.clone(),
                        self.wagons_at_hand(),
                        good.key.clone(),
                        pays,
                    );
                }
                _ => {}
            }
        }
        Ok(TradeView {
            wares,
            pack,
            regard: regard_percent(open.friendliness),
            merchant_purse: open.stall.copper(),
            party_purse: self.party_purse(),
        })
    }

    /// Where in [`World::animals`] the party's living animal `name` is, when
    /// it is what the good `kind` is.
    fn animal_for_sale(&self, kind: &str, name: &str) -> Option<usize> {
        let Some(StableGood::Animal(mob)) = &trade_book().good(kind)?.stable else {
            return None;
        };
        let animal = self.party_animals(mob.as_str()).find(|a| a.name == name)?;
        self.animals.iter().position(|other| other == animal)
    }

    /// Hands over `count` of the wagons at hand, one being driven last.
    fn sell_wagons(&mut self, count: u32) {
        self.unload_wagons(false);
        for _ in 0..count {
            let here = Some(self.party_spot());
            let standing = self.wagons.iter().position(|wagon| wagon.stands == here);
            let driven = || self.wagons.iter().position(|wagon| wagon.stands.is_none());
            if let Some(index) = standing.or_else(driven) {
                self.wagons.remove(index);
            }
        }
    }

    /// Closes a deal: everything in `buy` and `sell`, by good key, for the
    /// difference between the two. What is bought goes in the player's pack,
    /// and so do the coins. Everything is checked before anything moves.
    pub(super) fn trade(
        &mut self,
        id: PersonId,
        buy: BTreeMap<String, u32>,
        sell: BTreeMap<String, u32>,
    ) -> Result<Vec<Event>, CommandError> {
        let player = self.player_index()?;
        let mut open = self.open_stall(id)?;
        let book = trade_book();
        let wanted = |side: BTreeMap<String, u32>| -> Vec<(String, u32)> {
            side.into_iter().filter(|(_, count)| *count > 0).collect()
        };
        let (buy, sell) = (wanted(buy), wanted(sell));
        if buy.is_empty() && sell.is_empty() {
            return Err(CommandError::EmptyDeal);
        }
        // Prices in u64: a count and a price are both u32, so one line fits,
        // and there are far too few goods for the sum not to.
        let (mut cost, mut worth) = (0u64, 0u64);
        for (key, _) in buy.iter().chain(&sell) {
            // An animal of the party's own is sold under its name.
            let kind = key.split_once('/').map_or(key.as_str(), |(kind, _)| kind);
            if book.good(kind).is_none() {
                return Err(CommandError::UnknownGood(key.clone()));
            }
            if !open.merchant.stock.contains_key(kind) {
                return Err(CommandError::NotDealtIn {
                    person: id,
                    good: key.clone(),
                });
            }
        }
        for (key, count) in &buy {
            if book.good(key).is_none() {
                return Err(CommandError::UnknownGood(key.clone()));
            }
            let left = open.stall.left(key);
            if left < *count {
                return Err(CommandError::NotEnoughStock {
                    good: key.clone(),
                    left,
                });
            }
            let (price, _) = open.prices(key).expect("the good was checked");
            cost += u64::from(*count) * u64::from(price);
        }
        for (key, count) in &sell {
            if let Some((kind, name)) = key.split_once('/') {
                let animal = self
                    .animal_for_sale(kind, name)
                    .filter(|_| *count == 1)
                    .ok_or_else(|| CommandError::NotCarrying(name.to_string()))?;
                let (_, price) = open.prices(kind).expect("the good was checked");
                let price = hurt_price(price, &self.animals[animal]);
                if price == 0 {
                    return Err(CommandError::NotWorthACopper(kind.to_string()));
                }
                worth += u64::from(price);
                continue;
            }
            let good = book.good(key).expect("the good was checked");
            let has = match good.stable {
                Some(StableGood::Wagon) => self.wagons_at_hand(),
                Some(StableGood::Animal(_)) => 0,
                None => self.party_carries(|item| good.is(item)),
            };
            if has < *count {
                return Err(CommandError::NotCarrying(good.label.clone()));
            }
            let (_, price) = open.prices(key).expect("the good was checked");
            let price = worn_price(price, self.worst_condition(good));
            if price == 0 {
                return Err(CommandError::NotWorthACopper(key.clone()));
            }
            worth += u64::from(*count) * u64::from(price);
        }
        let paid = u32::try_from(cost.saturating_sub(worth)).unwrap_or(u32::MAX);
        let earned = u32::try_from(worth.saturating_sub(cost)).unwrap_or(u32::MAX);
        if self.party_purse() < paid {
            return Err(CommandError::PriceTooHigh { copper: paid });
        }
        if open.stall.copper() < earned {
            return Err(CommandError::MerchantCannotPay {
                person: id,
                copper: open.stall.copper(),
            });
        }

        // Nothing below can be refused.
        for (key, count) in &sell {
            if let Some((kind, name)) = key.split_once('/') {
                let animal = self.animal_for_sale(kind, name);
                self.animals.remove(animal.expect("the animal was checked"));
                open.stall.add(kind, 1);
                continue;
            }
            let good = book.good(key).expect("the good was checked");
            if good.stable.is_some() {
                self.sell_wagons(*count);
                open.stall.add(key, *count);
                continue;
            }
            self.take_worn_first(*count, |item| good.is(item));
            open.stall.add(key, *count);
        }
        let (_, consumed) = self.party_pays(paid);
        self.give_change(player, earned);
        open.stall.add_copper(paid);
        open.stall.take_copper(earned);
        let mut animals = Vec::new();
        for (key, count) in &buy {
            let good = book.good(key).expect("the good was checked");
            if let Some(stable) = &good.stable {
                for _ in 0..*count {
                    match stable {
                        StableGood::Animal(kind) => {
                            animals.extend(self.give_animal(kind, PersonId(player as u32)));
                        }
                        StableGood::Wagon => self.wagons.push(Wagon {
                            stands: Some(self.party_spot()),
                            ..Wagon::default()
                        }),
                    }
                }
                open.stall.take(key, *count);
                continue;
            }
            let mut item = good.item.clone();
            item.count = *count;
            self.sheet_mut(player)?.carry(item);
            open.stall.take(key, *count);
        }
        self.stalls.insert(id, open.stall);

        let mut events = vec![Event::Traded {
            person: id,
            bought: buy,
            sold: sell,
            paid,
            earned,
        }];
        events.extend(consumed);
        // Shared out first, so that each is said to be its rider's.
        let settled = self.settle_animals();
        for name in animals {
            if let Some(animal) = self.animals.iter().find(|animal| animal.name == name) {
                events.push(Event::AnimalBought {
                    name,
                    mob: animal.mob.clone(),
                    owner: animal.owner,
                });
            }
        }
        events.extend(settled);
        events.extend(self.advance(DEAL_MINUTES, AdvanceKind::Spend).events);
        Ok(events)
    }
}
