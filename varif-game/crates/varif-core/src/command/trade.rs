//! Buying and selling ([`crate::trade`]).

use super::*;
use crate::trade::{
    asking_price, is_coin, paying_price, regard_percent, trade_book, Merchant, Offer, PackLine,
    ShutWhy, Stall, TradeView, Ware, DEAL_MINUTES, STALLS_OPEN, STALLS_SHUT,
};

/// A merchant the party can trade with now.
struct OpenStall {
    merchant: &'static Merchant,
    stall: Stall,
    place: String,
    friendliness: u32,
}

impl OpenStall {
    /// What the merchant asks for one, and pays for one.
    fn prices(&self, good: &str) -> Option<(u32, u32)> {
        let book = trade_book();
        let base = book.good(good)?.base_price();
        let here = book.place_price(&self.place, good);
        Some((
            asking_price(base, here, self.friendliness),
            paying_price(base, here, self.friendliness),
        ))
    }
}

impl World {
    /// Days from day 0 of year 0 to today.
    fn absolute_day(&self) -> u64 {
        self.absolute_hour() / u64::from(HOURS_PER_DAY)
    }

    /// The merchant `id`, if the party could trade with them now, and why
    /// not otherwise: they must be near, willing to talk, and at an open
    /// stall.
    fn open_stall(&self, id: PersonId) -> Result<OpenStall, CommandError> {
        let person = self.person(id).ok_or(CommandError::UnknownPerson(id))?;
        let book = trade_book();
        let merchant = book
            .merchant(&person.key)
            .ok_or(CommandError::NotAMerchant(id))?;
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
        if rest == Some(self.date.weekday_name()) {
            return shut(ShutWhy::RestDay);
        }
        if !(STALLS_OPEN..STALLS_SHUT).contains(&self.hour) {
            return shut(ShutWhy::Night);
        }
        let at_stall = self
            .current_site(id)
            .and_then(|(_, site)| place.site(site?))
            .is_some_and(|site| site.key == merchant.stall);
        if !at_stall {
            return shut(ShutWhy::AwayFromStall);
        }
        let day = self.absolute_day();
        let stall = match self.stalls.get(&id) {
            Some(stall) => stall.on(merchant, day),
            None => Stall::full(merchant, day),
        };
        Ok(OpenStall {
            merchant,
            stall,
            place: place.key.clone(),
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
                    here: book.place_price(&open.place, &good.key),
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
                match dealt_in.and_then(|good| Some((good, open.prices(&good.key)?.1))) {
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
                }),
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
            if book.good(key).is_none() {
                return Err(CommandError::UnknownGood(key.clone()));
            }
            if !open.merchant.stock.contains_key(key) {
                return Err(CommandError::NotDealtIn {
                    person: id,
                    good: key.clone(),
                });
            }
        }
        for (key, count) in &buy {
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
            let good = book.good(key).expect("the good was checked");
            if self.party_goods(good) < *count {
                return Err(CommandError::NotCarrying(good.label.clone()));
            }
            let (_, price) = open.prices(key).expect("the good was checked");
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
            let good = book.good(key).expect("the good was checked");
            self.take_party_goods(good, *count);
            open.stall.add(key, *count);
        }
        let (_, consumed) = self.party_pays(paid);
        self.give_change(player, earned);
        open.stall.add_copper(paid);
        open.stall.take_copper(earned);
        for (key, count) in &buy {
            let mut item = book.good(key).expect("the good was checked").item.clone();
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
        events.extend(self.advance(DEAL_MINUTES, AdvanceKind::Spend).events);
        Ok(events)
    }

    /// How many of `good` the whole party carries and could sell. Worn items
    /// are not counted.
    fn party_goods(&self, good: &crate::trade::Good) -> u32 {
        self.party()
            .filter_map(|person| person.sheet.as_ref())
            .flat_map(|sheet| &sheet.inventory)
            .filter(|item| good.is(item))
            .fold(0, |sum, item| sum.saturating_add(item.count))
    }

    /// Takes `count` of `good` out of the party's packs, the player's first.
    /// The caller has checked that they are there.
    fn take_party_goods(&mut self, good: &crate::trade::Good, count: u32) {
        let mut left = count;
        let mut party: Vec<_> = self.people.iter_mut().filter(|p| p.in_party).collect();
        party.sort_by_key(|person| !person.is_player());
        for sheet in party.into_iter().filter_map(|p| p.sheet.as_mut()) {
            for item in sheet.inventory.iter_mut().filter(|item| good.is(item)) {
                let taken = item.count.min(left);
                item.count -= taken;
                left -= taken;
            }
            sheet.inventory.retain(|item| item.count > 0);
        }
        debug_assert_eq!(left, 0, "the packs were checked");
    }
}
