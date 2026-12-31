//! What the player tells their people to do in a fight in real time.
//!
//! Each fights in a style until told otherwise, in this fight and in those
//! after it ([`crate::World::fight_styles`]). On top of that they may be told
//! to go for one foe, until that foe is down or gone, or to go somewhere and
//! hold it.

use super::*;

/// How someone fights until told otherwise.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Style {
    /// Goes for the foes wherever they are, as far as the player's side of
    /// the field.
    #[default]
    Press,
    /// Stays by the player, and fights whoever comes near them.
    Close,
    /// Stays where they stand, and fights whoever comes there.
    Hold,
    /// Keeps away from the foes, behind the player: shoots, or strikes only
    /// at who comes for them.
    Back,
}

impl Style {
    pub const ALL: [Style; 4] = [Style::Press, Style::Close, Style::Hold, Style::Back];

    pub fn label(self) -> &'static str {
        match self {
            Style::Press => "Press on",
            Style::Close => "Stay close",
            Style::Hold => "Hold ground",
            Style::Back => "Keep back",
        }
    }
}

/// What one of the player's people has been told.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Orders {
    pub style: Style,
    /// The foe they are to go for, whatever their style.
    pub strike: Option<ActorKey>,
}

/// Something the player tells one of their people.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tell {
    Fight(Style),
    Strike(ActorKey),
    /// Go there and hold it.
    Go(Spot),
}

impl Live {
    /// Whether `who` can be told what to do: one of the party on their feet,
    /// and not the player.
    pub fn takes_orders(&self, fight: &Fight, who: ActorKey) -> bool {
        let follows = |f: &Combatant| f.is_up() && f.side == Side::PARTY;
        Some(who) != self.player && fight.fighter(who).is_some_and(follows)
    }

    /// Tells `who` what to do. False when they take no orders, or the foe
    /// they are to strike is none.
    pub fn tell(&mut self, fight: &Fight, who: ActorKey, what: Tell) -> bool {
        if !self.takes_orders(fight, who) {
            return false;
        }
        let Some(body) = self.bodies.get_mut(&who) else {
            return false;
        };
        match what {
            Tell::Fight(style) => {
                body.orders = Orders {
                    style,
                    strike: None,
                };
                body.home = body.at;
            }
            Tell::Strike(foe) => {
                let there = fight.fighter(foe);
                if there.is_none_or(|f| !f.is_up() || f.side == Side::PARTY) {
                    return false;
                }
                body.orders.strike = Some(foe);
            }
            Tell::Go(spot) => {
                body.orders = Orders {
                    style: Style::Hold,
                    strike: None,
                };
                body.home = spot;
            }
        }
        // They look up at once.
        body.mind = Mind::default();
        true
    }

    /// Whoever was told to go for someone who is down or gone goes back to
    /// how they fight.
    pub(super) fn forget_the_fallen(&mut self, fight: &Fight) {
        for body in self.bodies.values_mut() {
            let foe = body.orders.strike.and_then(|foe| fight.fighter(foe));
            if !foe.is_some_and(Combatant::is_up) {
                body.orders.strike = None;
            }
        }
    }
}
