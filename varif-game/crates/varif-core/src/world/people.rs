//! People: the person record, and the world's questions about the party, where people are and what they say.

use super::*;
use crate::caravan::{caravan_choice, CARAVANS_NODE};
use crate::dialogue::{
    buy_back_choice, captive_choice, lift_haunt_choice, litany_choice, repay_choice, sale_choice,
    surrender_choice, trade_choice,
};
use crate::favor::{doubt_node, DOUBT};
use crate::interpret::{pointing_node, POINTING};
use crate::rites::TEACH_LITANY_ATTITUDE;
use crate::trade::trade_book;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub key: String,
    pub name: String,
    /// How they are known in a place: "Pylgrym", "Innkeeper". The player,
    /// NPC and follower distinction lives on the sheet's [`crate::character::Role`].
    pub title: String,
    pub at: PlaceId,
    /// True for the player and for everyone who follows them: the company
    /// ([`crate::company`]).
    #[serde(default)]
    pub in_party: bool,
    /// True for a follower who stayed with the camp the player left standing
    /// ([`crate::standing_camp`]). They are out of the party until the two
    /// meet.
    #[serde(default, skip_serializing_if = "is_false")]
    pub at_camp: bool,
    /// True for a follower who was told to stay with the company when the
    /// player goes off with a few ([`World::going`]).
    #[serde(default, skip_serializing_if = "is_false")]
    pub stays_back: bool,
    /// The work they do in camp ([`crate::evening`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camp_job: Option<crate::evening::Job>,
    /// True for someone who never fights ([`World::fighting`]).
    #[serde(default, skip_serializing_if = "is_false")]
    pub noncombatant: bool,
    /// True for someone who can be asked to join the party. When the party
    /// arrives where they are, an [`crate::Event::RecruitOffered`] asks.
    #[serde(default)]
    pub recruitable: bool,
    /// Where inside [`Person::at`] they stand, when that place has sites.
    /// `None` for a follower travelling with the party, and for someone in a
    /// place with nowhere to walk to.
    #[serde(default)]
    pub site: Option<SiteId>,
    /// The shared character sheet. A person named only as cast leaves it empty.
    #[serde(default)]
    pub sheet: Option<Character>,
    /// Lines only this person has, on top of the world's general dialogue.
    #[serde(default)]
    pub dialogue: Vec<DialogueLine>,
    /// Where they are across the hours. Empty for someone who stays at
    /// [`Person::at`]. Replaced at runtime with [`crate::Command::SetSchedule`].
    /// A lookup reads this schedule and the world clock; it does not tick
    /// anyone forward.
    #[serde(default)]
    pub schedule: Schedule,
    /// A scripted conversation. Without one they talk through
    /// [`crate::default_tree`] of the general lines and their own.
    #[serde(default)]
    pub tree: Option<DialogueTree>,
    /// Named pictures the person can be shown with.
    #[serde(default)]
    pub sprites: Vec<Sprite>,
    /// True while this person is a follower the party dismissed. Recruiting
    /// them again clears it. A dialogue condition reads it, so a tree can
    /// offer a way back.
    #[serde(default, skip_serializing_if = "is_false")]
    pub dismissed: bool,
    /// What joining the party set aside, kept while they follow so that
    /// dismissal can give it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_joining: Option<BeforeJoining>,
    /// Where a dismissed follower stays until their schedule next moves
    /// them. Saves from before step 12a only: dismissal now sets
    /// [`Person::homeward`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stay: Option<Stay>,
    /// A dismissed follower's way home ([`crate::trip`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homeward: Option<Homeward>,
    /// How they travel when they choose their own way: home after being
    /// dismissed, or round a closed crossing. On foot unless their data
    /// says otherwise.
    #[serde(default, skip_serializing_if = "is_on_foot")]
    pub travel_mode: TravelMode,
    /// Killed ([`crate::Command::Kill`]). A dead person is not nearby,
    /// cannot be talked to, and leaves the party.
    #[serde(default, skip_serializing_if = "is_false")]
    pub dead: bool,
    /// The day they died. `None` for the living, and for someone who died
    /// before a save kept it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub died_on: Option<Date>,
    /// True for someone who keeps clear of every town, such as a robber on
    /// the road ([`crate::robbers`]): they are found nowhere until they turn
    /// up.
    #[serde(default, skip_serializing_if = "is_false")]
    pub out_of_sight: bool,
    /// The player has spoken with them, so what people say of the player no
    /// longer moves them ([`crate::mythos`]).
    #[serde(default, skip_serializing_if = "is_false")]
    pub met: bool,
    /// All the Neck knows them, so what becomes of them is a tale of the
    /// largest size ([`crate::burial`]). Donold is one.
    #[serde(default, skip_serializing_if = "is_false")]
    pub renowned: bool,
    /// Bound, and walking with the party ([`crate::captives`]): with it
    /// wherever it goes, and not of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captive: Option<crate::captives::Captive>,
    /// Buys captives ([`crate::slaver`]).
    #[serde(default, skip_serializing_if = "is_false")]
    pub slaver: bool,
    /// Sold to a slaver, and nowhere the party can go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sold: Option<crate::slaver::Sold>,
    /// A companion who will be gone after the next night's sleep.
    #[serde(default, skip_serializing_if = "is_false")]
    pub leaving: bool,
    /// Why they follow the player, or would ([`crate::staying`]). `None` for
    /// someone who only minds how they are treated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows_for: Option<crate::staying::Reason>,
    /// What moves their regard for the player ([`crate::cares`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cares: Vec<crate::cares::Care>,
    /// Flags lost each time they sleep, for someone who cannot keep a day in
    /// mind. Their tree sets one when they meet the player.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forgets: Vec<String>,
    /// Who thinks less of the player for travelling with them. Emptied when
    /// the price is paid, the first time they join.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shunned_by: Vec<Shunned>,
    /// How things stand with them while they follow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<crate::staying::Service>,
    /// When and why they left the player of their own will.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<crate::staying::Left>,
    /// Their own topics, shown while attached or while their flag is set
    /// ([`Topic::while_flag`]). A quest's topics live in its own file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<Topic>,
}

/// Travel modes are on foot unless written otherwise.
pub(crate) fn is_on_foot(mode: &TravelMode) -> bool {
    *mode == TravelMode::OnFoot
}

/// A faction that will not forgive the player someone's company.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shunned {
    pub faction: FactionId,
    /// How far the faction's hostility index toward the player falls.
    pub by: u32,
}

/// A dismissed follower's way home: from where they were dismissed to where
/// their schedule, or their post, had them at that minute.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Homeward {
    pub from: PlaceId,
    pub from_site: Option<SiteId>,
    pub to: PlaceId,
    pub to_site: Option<SiteId>,
    /// The minute they set off, counted from minute 0 of year 0.
    pub since: u64,
}

/// What joining the party overwrites, saved when someone joins.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BeforeJoining {
    /// Their role on joining. Dismissal gives back whether they were a
    /// follower; the attitude they earned while following is kept.
    pub role: Option<Role>,
    pub primary: Option<FactionId>,
    pub secondary: Vec<FactionId>,
    pub recruitable: bool,
    /// Their stored post: the place and site they keep when their schedule
    /// is empty.
    pub at: PlaceId,
    pub site: Option<SiteId>,
}

/// Where a dismissed follower stays, from the moment they were dismissed
/// until the clock reaches `until_hour` (an absolute hour), when their
/// schedule's span next changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stay {
    pub place: PlaceId,
    pub site: Option<SiteId>,
    pub until_hour: u64,
}

impl Person {
    pub fn is_player(&self) -> bool {
        self.sheet
            .as_ref()
            .is_some_and(|sheet| sheet.role.is_player())
    }

    /// Whether they are of the player's company, with them or in the camp.
    pub fn is_of_company(&self) -> bool {
        self.in_party || self.at_camp
    }

    pub fn is_follower(&self) -> bool {
        self.sheet
            .as_ref()
            .is_some_and(|sheet| sheet.role.is_follower())
    }
}

impl World {
    /// The people travelling with the party.
    pub fn party(&self) -> impl Iterator<Item = &Person> {
        self.people.iter().filter(|p| p.in_party)
    }

    /// The player, the person whose sheet says they are the player.
    pub fn player(&self) -> Option<&Person> {
        self.people.iter().find(|person| person.is_player())
    }

    /// The player's id, if the world has a player.
    pub fn player_id(&self) -> Option<PersonId> {
        self.people
            .iter()
            .position(|person| person.is_player())
            .map(|index| PersonId(index as u32))
    }

    /// NPCs whose sheet marks them as followers.
    pub fn followers(&self) -> impl Iterator<Item = &Person> {
        self.people.iter().filter(|person| person.is_follower())
    }

    /// Where `id` is now, as a place and an optional site. See
    /// [`World::current_site_of`].
    pub fn current_site(&self, id: PersonId) -> Option<(PlaceId, Option<SiteId>)> {
        self.current_site_of(self.person(id)?)
    }

    /// Where a person is now: where their schedule puts them at the current
    /// hour, or their stored post when the schedule is empty. Party members
    /// are with the party. A dismissed follower stays where they were
    /// dismissed until their schedule's span next changes. `None` while the
    /// schedule has them on the road, between places.
    ///
    /// This is what who is nearby, who can be talked to and who offers to
    /// join read, so an NPC is found where their schedule says.
    pub fn current_site_of(&self, person: &Person) -> Option<(PlaceId, Option<SiteId>)> {
        self.site_at_minute(person, self.absolute_minute())
    }

    /// Where a person is at the start of `absolute_hour`, by the rule of
    /// [`World::current_site_of`].
    pub(crate) fn site_at_hour(
        &self,
        person: &Person,
        absolute_hour: u64,
    ) -> Option<(PlaceId, Option<SiteId>)> {
        self.site_at_minute(person, absolute_hour * 60)
    }

    /// Where a person is at `minute`, counted from minute 0 of year 0, by the
    /// rule of [`World::current_site_of`]. A trip a crossing change altered
    /// puts them where it has them ([`crate::trip`]).
    pub(crate) fn site_at_minute(
        &self,
        person: &Person,
        minute: u64,
    ) -> Option<(PlaceId, Option<SiteId>)> {
        let absolute_hour = minute / 60;
        if person.in_party {
            return Some((person.at, person.site));
        }
        if person.at_camp {
            return None;
        }
        // Their own post is kept, to go back to.
        if person.captive.is_some() {
            return Some((self.party_at, self.party_site));
        }
        if person.out_of_sight {
            return None;
        }
        if let Some(position) = self.homeward_position(person, minute) {
            return position.site();
        }
        if let Some(stay) = person.stay {
            if absolute_hour < stay.until_hour {
                return Some((stay.place, stay.site));
            }
        }
        if let Some(position) = self.detour_position(person, minute) {
            return position.site();
        }
        match person.schedule.at(absolute_hour) {
            Some(whereabouts) if whereabouts.on_the_road.is_some() => None,
            Some(whereabouts) => Some((whereabouts.place, whereabouts.site)),
            None => Some((person.at, person.site)),
        }
    }

    /// Where an NPC stands on the town grid of the place they are in, in
    /// sixteenths of a cell: along their walk, or else idling round the cell
    /// of the site [`World::current_site`] puts them at ([`crate::idle`]).
    /// `None` in a place with no grid, away from any site, and on the road.
    pub fn npc_pos(&self, id: PersonId) -> Option<CellPos> {
        if let Some(walk) = self.npc_walks.get(&id) {
            return Some(walk.position());
        }
        self.idle_pos(id)
            .or_else(|| self.post_cell(id).map(CellPos::at_cell))
    }

    /// The cell of the site [`World::current_site`] puts someone at.
    fn post_cell(&self, id: PersonId) -> Option<(u32, u32)> {
        let (place, site) = self.current_site(id)?;
        self.place(place)?.site_cell(site?)
    }

    /// The cell an NPC stands on. See [`World::npc_pos`].
    pub fn npc_cell(&self, id: PersonId) -> Option<(u32, u32)> {
        self.npc_pos(id).map(CellPos::cell)
    }

    /// The people where the party stands who could be recruited into it.
    pub fn recruit_offers(&self) -> Vec<PersonId> {
        self.people
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                p.recruitable
                    && !p.in_party
                    && p.captive.is_none()
                    && self
                        .current_site_of(p)
                        .is_some_and(|(place, _)| place == self.party_at)
            })
            .map(|(i, _)| PersonId(i as u32))
            .collect()
    }

    /// The grid cell the party stands on, in a place with a grid. A save from
    /// before positions falls back to the cell of the site the party is at.
    pub fn party_cell(&self) -> Option<(u32, u32)> {
        if let Some(pos) = self.party_pos {
            return Some(pos.cell());
        }
        self.place(self.party_at)?.site_cell(self.party_site?)
    }

    /// The NPCs where the player stands, followers included, in the order of
    /// the people table. Someone without a sheet is cast only and is left out.
    ///
    /// In a place with a grid, the people standing within
    /// [`INTERACTION_RANGE`] cells of the party (counting a diagonal as one),
    /// by [`World::npc_cell`], are nearby, and so are those idling round a
    /// site that close, who come when called. Someone still walking over to
    /// their new site is near only once they are close. In a place with
    /// sites but no grid, only the people at the site the party stands at
    /// are: a warden at the gate is not near someone in the palace.
    /// Followers are nearby everywhere, but for those who wait outside a town
    /// ([`World::company_here`]). A place with no sites has everyone there nearby.
    pub fn nearby_npcs(&self) -> Vec<PersonId> {
        // With no player there is no one to be near.
        if self.player().is_none() {
            return Vec::new();
        }
        // In a town the rest of the company may be outside it.
        let company = self.company_here();
        if self.away() {
            return self
                .people
                .iter()
                .enumerate()
                .filter(|(i, person)| {
                    person.in_party
                        && !self.is_out(PersonId(*i as u32))
                        && !person.dead
                        && person
                            .sheet
                            .as_ref()
                            .is_some_and(|sheet| !sheet.role.is_player())
                })
                .map(|(i, _)| PersonId(i as u32))
                .collect();
        }
        // Where the party is, as travel, walking, sleep and camp read it.
        let here = self.party_at;
        let place = self.place(here);
        let sited = place.is_some_and(|place| !place.sites.is_empty());
        let standing = self.party_site;
        let party_cell = place
            .filter(|place| place.grid.is_some())
            .and(self.party_cell());
        let near = |id: PersonId, site: Option<SiteId>| match party_cell {
            Some((px, py)) => {
                let close =
                    |(x, y): (u32, u32)| x.abs_diff(px).max(y.abs_diff(py)) <= INTERACTION_RANGE;
                self.npc_cell(id).is_some_and(close)
                    || (!self.npc_walks.contains_key(&id) && self.post_cell(id).is_some_and(close))
            }
            None => site == standing,
        };
        self.people
            .iter()
            .enumerate()
            .filter(|(i, person)| {
                let Some((place, site)) = self.current_site_of(person) else {
                    return false;
                };
                place == here
                    && !person.dead
                    && person.captive.is_none()
                    && person
                        .sheet
                        .as_ref()
                        .is_some_and(|sheet| !sheet.role.is_player())
                    && match person.in_party {
                        true => company.contains(&PersonId(*i as u32)),
                        false => !sited || near(PersonId(*i as u32), site),
                    }
            })
            .map(|(i, _)| PersonId(i as u32))
            .collect()
    }

    /// What the player says to ask `id` along, for someone who can be asked
    /// and whose own tree has no line for it. Nobody unfriendly comes, and
    /// someone who left of their own will comes back when they choose to
    /// ([`crate::staying`]).
    fn join_choice(&self, id: PersonId) -> Option<Choice> {
        let person = self
            .person(id)
            .filter(|p| p.recruitable && !p.is_of_company() && p.left.is_none())?;
        if self.standing(id)?.friendliness <= crate::npc::LOW_BAND_TOP {
            return None;
        }
        let asks = |choice: &Choice| choice.actions.contains(&Action::Recruit);
        let own = person.tree.iter().flat_map(|tree| &tree.nodes);
        if own.flat_map(|node| &node.choices).any(asks) {
            return None;
        }
        let names = person.shunned_by.iter();
        let names: Vec<String> = names.map(|s| self.faction_name(&s.faction)).collect();
        Some(crate::dialogue::join_choice(&names))
    }

    /// Where an NPC stands toward the player: their attitude, their primary
    /// faction's hostility index toward the player, and the friendliness of
    /// the two. `None` for the player and for someone without a sheet.
    pub fn standing(&self, id: PersonId) -> Option<Standing> {
        let sheet = self.person(id)?.sheet.as_ref()?;
        let attitude = sheet.role.attitude()?;
        let hostility = self.hostility_toward(&sheet.primary, &FactionId::PLAYER);
        Some(Standing::new(attitude, hostility, sheet.role.is_follower()))
    }

    /// The tree the person talks through: their own, or else the
    /// [`default_tree`] of the general lines and their own flat lines.
    /// `None` for someone who isn't in the world.
    pub fn tree_of(&self, id: PersonId) -> Option<DialogueTree> {
        let person = self.person(id)?;
        Some(match &person.tree {
            Some(tree) => tree.clone(),
            None => {
                let lines: Vec<DialogueLine> = self
                    .dialogue
                    .iter()
                    .chain(&person.dialogue)
                    .cloned()
                    .collect();
                default_tree(&lines)
            }
        })
    }

    /// The farewell the person says as the player leaves a talk with them
    /// built from flat lines: one of their own [`Bucket::Farewell`] lines,
    /// or one of the world's general ones when they have none. Several take
    /// turns by the day. `None` for someone with a tree of their own, and
    /// when no farewell has any words.
    pub fn farewell_of(&self, id: PersonId) -> Option<&DialogueLine> {
        let person = self.person(id)?;
        if person.tree.is_some() {
            return None;
        }
        [&person.dialogue, &self.dialogue]
            .into_iter()
            .find_map(|lines| {
                let farewells: Vec<&DialogueLine> = lines
                    .iter()
                    .filter(|l| l.bucket == Bucket::Farewell && !l.reply.trim().is_empty())
                    .collect();
                let turn = self.date.day_of_year as usize;
                farewells.get(turn % farewells.len().max(1)).copied()
            })
    }

    /// The key of the node the conversation is at.
    pub(crate) fn current_node_key(&self) -> &str {
        self.conversation_node.as_deref().unwrap_or(DEFAULT_START)
    }

    /// The choices of the person's dialogue tree on offer now: those at the
    /// current node whose condition holds and whose coins and item gifts
    /// and takings can be paid. Outside a conversation with them, the choices at the node
    /// a conversation would open at now, or none if no entry holds.
    pub(crate) fn offered_choices(&self, id: PersonId) -> Vec<Choice> {
        self.offered(id).into_iter().map(|o| o.choice).collect()
    }

    /// As [`World::offered_choices`], with the topic each choice came from:
    /// the node's own choices first, then, at a hub, the attached topics
    /// placed there, in the order attached.
    pub(crate) fn offered(&self, id: PersonId) -> Vec<Offered> {
        let key = if self.conversation == Some(id) {
            Some(self.current_node_key().to_string())
        } else {
            self.opening_of(id).map(|(key, _)| key)
        };
        let Some(key) = key else {
            return Vec::new();
        };
        let Some(node) = self.node_of(id, &key) else {
            return Vec::new();
        };
        let usable =
            |choice: &Choice| choice.when.holds(self, id) && self.can_pay(id, &choice.actions);
        let here = key.split_once('/').map(|(quest, _)| quest);
        let mut out: Vec<Offered> = node
            .choices
            .iter()
            .filter(|choice| usable(choice))
            .map(|choice| Offered {
                choice: qualified(choice.clone(), here),
                topic: None,
            })
            .collect();
        if self.is_hub(id, &key) {
            // Without a shared tongue there is trade by pointing, places in a
            // caravan with it, and that is all.
            let pointing = key == POINTING;
            let topics = if pointing {
                Vec::new()
            } else {
                self.topics_of(id)
            };
            for (topic_id, topic) in topics {
                let placed = match &topic.at {
                    TopicPlace::Hubs => true,
                    TopicPlace::Node(at) => at == &key,
                    TopicPlace::Opening => false,
                };
                if placed && usable(&topic.choice) {
                    let quest = topic_id.split_once('/').map(|(quest, _)| quest);
                    out.push(Offered {
                        choice: qualified(topic.choice, quest),
                        topic: Some(topic_id),
                    });
                }
            }
            if let Some(choice) = self.join_choice(id).filter(|_| !pointing) {
                out.push(Offered {
                    choice,
                    topic: None,
                });
            }
            if !pointing {
                let asked = self.errand_choices(id).into_iter();
                out.extend(asked.map(|choice| Offered {
                    choice,
                    topic: None,
                }));
            }
            let trades = |person: &Person| trade_book().merchant(&person.key).is_some();
            if self.person(id).is_some_and(trades) {
                out.push(Offered {
                    choice: trade_choice(),
                    topic: None,
                });
            }
            // A town's business waits for a town: out of one, a follower has
            // none to do there.
            let in_reach = !(self.away() && self.person(id).is_some_and(|p| p.in_party));
            if in_reach && self.knows_caravans(id) {
                out.push(Offered {
                    choice: caravan_choice(),
                    topic: None,
                });
            }
            let owed = self.owed_to(id);
            if !pointing && owed > 0 && self.party_purse() >= owed {
                out.push(Offered {
                    choice: repay_choice(owed),
                    topic: None,
                });
            }
            // Hands held out are plain in any tongue.
            let sentence = self.halved_sentence_at(self.party_at);
            for (sentence, pay) in sentence.iter().flat_map(|s| [(s, false), (s, true)]) {
                let dear = pay && sentence.copper.is_none_or(|c| self.party_purse() < c);
                if dear || !self.takes_surrender(id) {
                    continue;
                }
                if let Some(choice) = surrender_choice(sentence, pay) {
                    out.push(Offered {
                        choice,
                        topic: None,
                    });
                }
            }
            for (captive, ransom) in self.takes_captives(id).into_iter().filter(|_| in_reach) {
                let Some(person) = self.person(captive) else {
                    continue;
                };
                out.push(Offered {
                    choice: captive_choice(&person.key, &person.name, ransom),
                    topic: None,
                });
            }
            for (captive, copper) in self.sales(id).into_iter().filter(|_| in_reach) {
                if let Some(person) = self.person(captive) {
                    out.push(Offered {
                        choice: sale_choice(&person.key, &person.name, copper),
                        topic: None,
                    });
                }
            }
            for (sold, copper) in self.buy_backs(id).into_iter().filter(|_| in_reach) {
                let person = self.person(sold).filter(|_| self.party_purse() >= copper);
                if let Some(person) = person {
                    out.push(Offered {
                        choice: buy_back_choice(&person.key, &person.name, copper),
                        topic: None,
                    });
                }
            }
            if !pointing && self.would_teach_litany(id) {
                out.push(Offered {
                    choice: litany_choice(),
                    topic: None,
                });
            }
            // A companion speaks it in camp instead, for nothing.
            let hired = !pointing && self.person(id).is_some_and(|p| !p.in_party);
            if let Some(haunt) = self.haunts.first().filter(|_| hired) {
                let choice = lift_haunt_choice(haunt.mob.name());
                if usable(&choice) {
                    out.push(Offered {
                        choice,
                        topic: None,
                    });
                }
            }
        }
        out
    }

    /// Whether the person knows the litany.
    pub fn knows_litany(&self, id: PersonId) -> bool {
        self.person(id)
            .and_then(|p| p.sheet.as_ref())
            .is_some_and(|sheet| sheet.litany)
    }

    /// Whether the person would teach the player the litany now: a Kraiark
    /// who knows it, and who follows the player or thinks well enough of
    /// them, while the player does not know it.
    fn would_teach_litany(&self, id: PersonId) -> bool {
        let willing = self
            .person(id)
            .and_then(|p| p.sheet.as_ref())
            .is_some_and(|sheet| {
                sheet.role.is_follower()
                    || sheet
                        .role
                        .attitude()
                        .is_some_and(|index| index >= TEACH_LITANY_ATTITUDE)
            });
        willing
            && self.knows_litany(id)
            && self.is_kraiark(id)
            && self
                .player_id()
                .is_some_and(|player| !self.knows_litany(player))
    }

    /// Whether the person could lift a haunt from the player now: a Kraiark
    /// who knows the litany, while something haunts the player.
    fn could_lift_haunt(&self, id: PersonId) -> bool {
        !self.haunts.is_empty() && self.knows_litany(id) && self.is_kraiark(id)
    }

    /// The node with this key in the person's conversation: a node of their
    /// tree, `quest/node` of a quest's dialogue for them, or a node of a
    /// fireside talk ([`crate::talks`]).
    pub fn node_of(&self, id: PersonId, key: &str) -> Option<Node> {
        if key == CARAVANS_NODE {
            return self.knows_caravans(id).then(|| self.caravan_node());
        }
        if key == POINTING {
            return Some(pointing_node());
        }
        if key == DOUBT {
            return Some(doubt_node());
        }
        if let Some(node) = self.talk_node(key) {
            return Some(node);
        }
        match key.split_once('/') {
            Some((quest, node)) => {
                let person = self.person(id)?;
                self.quest(quest)?
                    .dialogue_for(&person.key)?
                    .node(node)
                    .cloned()
            }
            None => self.tree_of(id)?.node(key).cloned(),
        }
    }

    /// True when topics are offered at the node: a node of the person's own
    /// tree marked as a hub, or one an entry opens at.
    pub fn is_hub(&self, id: PersonId, key: &str) -> bool {
        if key.contains('/') {
            return false;
        }
        if key == POINTING {
            return true;
        }
        let Some(tree) = self.tree_of(id) else {
            return false;
        };
        tree.node(key).is_some_and(|n| n.hub) || tree.entries.iter().any(|e| e.node == key)
    }

    /// Where a conversation with the person would open now: the `next` node
    /// of the latest attached opening topic whose condition holds, or else
    /// the node of the first entry of their tree that holds. The topic, with
    /// its id, comes back when one opens it. Without a shared tongue or an
    /// interpreter it opens at [`POINTING`], and no topic does.
    pub(crate) fn opening_of(&self, id: PersonId) -> Option<(String, Option<(String, Topic)>)> {
        if !self.understanding(id).can_talk() {
            return Some((POINTING.to_string(), None));
        }
        let openings = self
            .topics_of(id)
            .into_iter()
            .rev()
            .filter(|(_, t)| t.at == TopicPlace::Opening && t.choice.when.holds(self, id));
        for (topic_id, topic) in openings {
            let quest = topic_id.split_once('/').map(|(quest, _)| quest);
            let next = qualified(topic.choice.clone(), quest).next;
            if let Some(next) = next.filter(|n| n != BACK) {
                if self.node_of(id, &next).is_some() {
                    return Some((next, Some((topic_id, topic))));
                }
            }
        }
        let tree = self.tree_of(id)?;
        tree.entries
            .iter()
            .find(|entry| entry.when.holds(self, id))
            .map(|entry| (entry.node.clone(), None))
    }

    /// Whether the `GiveItem` and `TakeItem` actions together find enough of
    /// each item in the pack it comes from, the party's coins cover the
    /// `Pay` actions, an NPC who is to teach the litany knows
    /// it, and one who is to lift a haunt can.
    pub(super) fn can_pay(&self, npc: PersonId, actions: &[Action]) -> bool {
        if actions.contains(&Action::LiftHaunt) && !self.could_lift_haunt(npc) {
            return false;
        }
        let player = self.player().and_then(|p| p.sheet.as_ref());
        let npc = self.person(npc).and_then(|p| p.sheet.as_ref());
        let held = |sheet: Option<&Character>, name: &str| -> u32 {
            sheet.map_or(0, |sheet| {
                sheet
                    .inventory
                    .iter()
                    .filter(|item| item.name == name)
                    .fold(0u32, |sum, item| sum.saturating_add(item.count))
            })
        };
        if actions.contains(&Action::TeachLitany) && !npc.is_some_and(|sheet| sheet.litany) {
            return false;
        }
        // Total what the whole choice asks of each pack, so two small gifts
        // of one item are not each judged on their own.
        let mut from_npc: Vec<(&str, u32)> = Vec::new();
        let mut from_player: Vec<(&str, u32)> = Vec::new();
        let mut copper = 0u32;
        for action in actions {
            let (needs, item, count) = match action {
                Action::GiveItem { item, count } => (&mut from_npc, item, *count),
                Action::TakeItem { item, count } => (&mut from_player, item, *count),
                Action::Pay { copper: more } => {
                    copper = copper.saturating_add(*more);
                    continue;
                }
                _ => continue,
            };
            match needs.iter_mut().find(|(name, _)| name == item) {
                Some((_, total)) => *total = total.saturating_add(count),
                None => needs.push((item, count)),
            }
        }
        self.party_purse() >= copper
            && from_npc
                .iter()
                .all(|(name, total)| held(npc, name) >= *total)
            && from_player
                .iter()
                .all(|(name, total)| held(player, name) >= *total)
    }

    /// What the NPC says now: the line of the current node of their tree.
    /// `None` when no one is talking or the line is blank.
    pub fn npc_line(&self) -> Option<String> {
        let id = self.conversation?;
        let line = self.node_of(id, self.current_node_key())?.line;
        (!line.trim().is_empty()).then_some(line)
    }

    /// What the player can say to an NPC right now: the choices on offer at
    /// the current node of their tree, in order. A choice gated on one bucket
    /// alone, as every line of a default tree is, is labelled with that
    /// bucket's name. Any other has a blank label.
    pub fn dialogue_options(&self, id: PersonId) -> Vec<DialogueOption> {
        if self.standing(id).is_none() {
            return Vec::new();
        }
        self.offered_choices(id)
            .into_iter()
            .map(|choice| DialogueOption {
                label: match choice.when {
                    Condition::Bucket(bucket) => bucket.name(),
                    _ => String::new(),
                },
                text: choice.text,
            })
            .collect()
    }

    /// The people at a place who are not in the party, where their schedules
    /// put them now.
    pub fn residents(&self, at: PlaceId) -> impl Iterator<Item = &Person> {
        self.people.iter().filter(move |p| {
            !p.in_party
                && !p.dead
                && p.captive.is_none()
                && self
                    .current_site_of(p)
                    .is_some_and(|(place, _)| place == at)
        })
    }
}
