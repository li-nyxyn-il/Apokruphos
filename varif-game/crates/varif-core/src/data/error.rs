//! Why a data file was refused.

use super::*;

/// What is wrong with a dialogue tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeProblem {
    /// The tree has no entry, so no conversation could open.
    NoEntries,
    /// A crime action names no crime kind.
    BlankCrimeKind,
    /// No Beyond in `data/beyonds.ron` is offended by an act of this key.
    UnknownGraveAct(String),
    /// A grave act where the player is not asked, so cannot be warned.
    UnwarnedGraveAct(String),
    /// No Insight in `data/beyonds.ron` has this key.
    UnknownInsight(String),
    /// No text in `data/texts.ron` has this key.
    UnknownText(String),
    /// A standing that is not from -1 to 3.
    BadStanding(i32),
    /// A tale of a size that is not from 1 to 3.
    BadTaleSize(u32),
    /// Two nodes share this key.
    DuplicateNode(String),
    /// An entry or a choice leads to a node that is not there.
    MissingNode(String),
    /// An hour that is not from 0 to 23.
    BadHour(u32),
    /// `PartyAtSite` names a site the person's place does not have.
    UnknownSite(String),
    /// A flag with no name.
    BlankFlag,
    /// A node shows a sprite the person does not have.
    UnknownSprite(String),
    /// A journal entry with no text, which the game refuses to write.
    BlankJournal,
    /// A hostility change from a faction toward itself, which the game
    /// refuses.
    HostilityTowardItself(FactionId),
    /// A given or taken item with no name.
    BlankItemName,
    /// An item to grant that could not be carried, with the reason.
    BadGrantedItem(String),
    /// A condition or action names a faction that is not in the factions
    /// file.
    UnknownFaction(String),
    /// A reveal or a knowledge condition the game would refuse, with the
    /// reason.
    BadKnowledge(String),
    /// Something that needs a key or a name has a blank one: a quest, a
    /// stage, a topic, a person.
    Blank(&'static str),
    /// A node key with a `/` (kept for quest nodes) or the reserved `<back>`.
    ReservedNodeKey(String),
    /// A node names its speaker outside a fireside talk.
    SpeaksForAnother(String),
    /// Two topics share this key.
    DuplicateTopic(String),
}

impl fmt::Display for TreeProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TreeProblem::NoEntries => write!(f, "the tree has no entry"),
            TreeProblem::DuplicateNode(key) => write!(f, "two nodes share the key \"{key}\""),
            TreeProblem::MissingNode(key) => write!(f, "nothing is called \"{key}\" in the tree"),
            TreeProblem::UnknownGraveAct(key) => {
                write!(f, "no Beyond is offended by an act called \"{key}\"")
            }
            TreeProblem::UnwarnedGraveAct(key) => write!(
                f,
                "the grave act \"{key}\" is not on a choice, so nobody warns the player"
            ),
            TreeProblem::UnknownInsight(key) => write!(f, "no Insight is called \"{key}\""),
            TreeProblem::UnknownText(key) => write!(f, "no text is called \"{key}\""),
            TreeProblem::BadStanding(standing) => {
                write!(f, "a standing of {standing} is not from -1 to 3")
            }
            TreeProblem::BadTaleSize(size) => write!(f, "a tale of size {size} is not from 1 to 3"),
            TreeProblem::BadHour(hour) => write!(f, "the hour {hour} is not from 0 to 23"),
            TreeProblem::UnknownSite(key) => write!(f, "the place has no site \"{key}\""),
            TreeProblem::BlankFlag => write!(f, "a flag has no name"),
            TreeProblem::BadKnowledge(reason) => write!(f, "{reason}"),
            TreeProblem::UnknownSprite(name) => write!(f, "there is no sprite \"{name}\""),
            TreeProblem::BlankJournal => write!(f, "a journal entry has no text"),
            TreeProblem::BlankCrimeKind => write!(f, "a crime action names no crime kind"),
            TreeProblem::HostilityTowardItself(faction) => write!(
                f,
                "a hostility change is from {} toward itself",
                faction.key()
            ),
            TreeProblem::BlankItemName => write!(f, "an item to give or take has no name"),
            TreeProblem::BadGrantedItem(reason) => {
                write!(f, "an item to grant cannot be carried: {reason}")
            }
            TreeProblem::UnknownFaction(key) => write!(f, "there is no faction \"{key}\""),
            TreeProblem::Blank(what) => write!(f, "{what} is blank"),
            TreeProblem::SpeaksForAnother(key) => write!(
                f,
                "the node \"{key}\" names who speaks, which only a fireside talk can"
            ),
            TreeProblem::ReservedNodeKey(key) => write!(
                f,
                "the node key \"{key}\" may not hold a / or be \"{}\"",
                crate::quest::BACK
            ),
            TreeProblem::DuplicateTopic(key) => write!(f, "two topics share the key \"{key}\""),
        }
    }
}

/// What is wrong with a data file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataError {
    /// Someone cares about an act twice over, not at all or too much
    /// ([`crate::cares::bad_care`]).
    BadCare {
        person: String,
        act: &'static str,
    },
    Parse(String),
    BadStartDate {
        year: u32,
        month: u32,
        day: u32,
    },
    /// The start hour was not from 0 to 23.
    BadStartHour {
        hour: u32,
    },
    DuplicatePlace(String),
    DuplicatePerson(String),
    UnknownPlace {
        key: String,
        used_by: String,
    },
    RoadToItself(String),
    DuplicateRoad {
        from: String,
        to: String,
    },
    /// A leaguestone stands at one end of its road, or past it.
    LeaguestoneOffRoad {
        from: String,
        to: String,
    },
    /// A road's shape has a single point, or a point off the map.
    BadRoadShape {
        from: String,
        to: String,
        problem: String,
    },
    /// What is wrong with a river or lake.
    BadWater(String),
    DuplicateSite {
        place: String,
        site: String,
    },
    NoGate(String),
    BadSheet {
        person: String,
        error: SheetError,
    },
    TwoPlayers,
    /// A dialogue line has no words for the player to say. `owner` is the
    /// person it belongs to, or "the general dialogue".
    BlankDialogue {
        owner: String,
    },
    /// A person names a site that their place does not have.
    UnknownSite {
        person: String,
        place: String,
        site: String,
    },
    /// A person in a place with sites was not given one. Followers are
    /// excused: they travel with the party.
    MissingSite {
        person: String,
        place: String,
    },
    /// A schedule span lasts no hours.
    EmptySpan {
        person: String,
    },
    /// A travel span named one end of the road and not the other.
    RoadNeedsTwoEnds {
        person: String,
    },
    /// A person's dialogue tree is not sound.
    BadTree {
        person: String,
        problem: TreeProblem,
    },
    /// Two of a person's sprites share a name.
    DuplicateSprite {
        person: String,
        sprite: String,
    },
    /// A quest file could not be loaded. `file` is its name without
    /// `.ron`, and `problem` says what was wrong inside it.
    QuestFile {
        file: String,
        problem: String,
    },
    /// A people file could not be loaded. `file` is its name without
    /// `.ron`, and `error` is what was wrong inside it.
    PeopleFile {
        file: String,
        error: Box<DataError>,
    },
    /// A people file's name is not the key of the person inside it.
    FileKeyMismatch {
        file: String,
        key: String,
    },
    /// The person has no character sheet, so there is no one to talk to.
    NoSheet(String),
    /// The factions file could not be read.
    FactionsParse(String),
    /// Two factions share this key.
    DuplicateFaction(String),
    /// A faction key that is empty or holds anything but lower-case
    /// letters, digits, `_` and `-`.
    BadFactionKey(String),
    /// A faction with no name. The value is its key.
    BlankFactionName(String),
    /// The factions file has no `player` faction.
    NoPlayerFaction,
    /// The `player` faction is marked joinable.
    PlayerJoinable,
    /// A faction key that is not in the factions file. `owner` says where
    /// it was found: a person key, "<faction> hostility", or
    /// "<person>'s dialogue".
    UnknownFaction {
        owner: String,
        key: String,
    },
    /// A hostility index outside 0 to 100.
    HostilityOutOfRange {
        from: String,
        toward: String,
        index: u32,
    },
    /// A faction's head is not a person in the world.
    UnknownHead {
        faction: String,
        person: String,
    },
    /// A faction's head does not belong to that faction.
    HeadNotMember {
        faction: String,
        person: String,
    },
    /// Something in a faction's hierarchy, roles, holders or the crime
    /// kinds that cannot be: `problem` says what.
    FactionProblem {
        faction: String,
        problem: String,
    },
    /// Two regions share this key.
    DuplicateRegion(String),
    /// A region key that is empty or holds anything but lower-case letters,
    /// digits, `_` and `-`.
    BadRegionKey(String),
    /// A region with no name. The value is its key.
    BlankRegionName(String),
    /// A place names a region that is not in the world's list.
    UnknownRegion {
        place: String,
        region: String,
    },
    /// A road of no leagues.
    NoLeagues {
        from: String,
        to: String,
    },
    /// A crossing with a blank key, on the road between `from` and `to`.
    BlankCrossingKey {
        from: String,
        to: String,
    },
    /// Two crossings share this key.
    DuplicateCrossing(String),
    /// A crossing further along its road than the road is long.
    CrossingPastRoadEnd(String),
    /// A crossing that lists no modes, so nothing could ever cross it.
    NoCrossingModes(String),
    /// A road whose encounter chance is over 100.
    BadEncounterChance {
        from: String,
        to: String,
        chance: u32,
    },
    /// A place key that is empty or holds anything but lower-case letters,
    /// digits and `-`.
    BadPlaceKey(String),
    /// A site key that breaks the same rule as place keys.
    BadSiteKey {
        place: String,
        site: String,
    },
    /// A travel span walks between two places that no road joins.
    NoRoadForLeg {
        person: String,
        from: String,
        to: String,
    },
    /// A travel span's place is not the end of the road it walks toward.
    LegNotToPlace {
        person: String,
    },
    /// A span names a site and a road at once: someone on the road is at
    /// no site.
    SiteOnTheRoad {
        person: String,
    },
    /// The map layout file could not be read.
    LayoutParse(String),
    /// A town grid names a place that is not in the file.
    TownForUnknownPlace(String),
    /// Two town grids for one place.
    DuplicateTown(String),
    /// A town grid for a place with no sites, so nothing to walk between.
    TownWithoutSites(String),
    /// A town grid's layers are not one rectangle of the same size.
    BadTownShape {
        place: String,
        problem: String,
    },
    /// A town grid cell holds a character its layer does not use.
    BadTownCell {
        place: String,
        layer: String,
        x: u32,
        y: u32,
        found: char,
    },
    /// A site of the place has no cell on its town grid.
    UnplacedSite {
        place: String,
        site: String,
    },
    /// A town grid places a site the place does not have.
    UnknownTownSite {
        place: String,
        site: String,
    },
    /// A site's cell is off the town grid.
    SiteOffGrid {
        place: String,
        site: String,
    },
    /// A site stands on a cell no one can stand on.
    SiteNotWalkable {
        place: String,
        site: String,
    },
    /// No walk from a gate reaches a site.
    SiteUnreachable {
        place: String,
        site: String,
    },
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DataError::Parse(message) => write!(f, "the file could not be read: {message}"),
            DataError::BadStartDate { year, month, day } => {
                write!(f, "the start date {day}/{month}/{year} is not a real date")
            }
            DataError::BadStartHour { hour } => {
                write!(f, "the start hour {hour} is not from 0 to 23")
            }
            DataError::DuplicatePlace(key) => write!(f, "two places share the key \"{key}\""),
            DataError::DuplicatePerson(key) => write!(f, "two people share the key \"{key}\""),
            DataError::UnknownPlace { key, used_by } => {
                write!(
                    f,
                    "{used_by} names a place \"{key}\" that is not in the file"
                )
            }
            DataError::RoadToItself(key) => write!(f, "a road joins \"{key}\" to itself"),
            DataError::DuplicateRoad { from, to } => {
                write!(f, "there are two roads between \"{from}\" and \"{to}\"")
            }
            DataError::LeaguestoneOffRoad { from, to } => write!(
                f,
                "a leaguestone on the road from \"{from}\" to \"{to}\" does not stand between its ends"
            ),
            DataError::BadRoadShape { from, to, problem } => write!(
                f,
                "the shape of the road from \"{from}\" to \"{to}\" {problem}"
            ),
            DataError::BadWater(problem) => write!(f, "{problem}"),
            DataError::DuplicateSite { place, site } => {
                write!(f, "two sites in \"{place}\" share the key \"{site}\"")
            }
            DataError::NoGate(place) => {
                write!(f, "\"{place}\" has sites but no gate to come in by")
            }
            DataError::BadSheet { person, error } => {
                write!(f, "{person}'s sheet is not valid: {error}")
            }
            DataError::TwoPlayers => write!(f, "two people are the player"),
            DataError::BlankDialogue { owner } => {
                write!(f, "a line in {owner} has nothing to say")
            }
            DataError::UnknownSite {
                person,
                place,
                site,
            } => write!(f, "{person} names a site \"{site}\" that is not in {place}"),
            DataError::MissingSite { person, place } => {
                write!(f, "{person} is in {place} but names no site")
            }
            DataError::BadCare { person, act } => write!(
                f,
                "{person} cares about \"{act}\" twice, or by 0, or by more than {}",
                crate::cares::MOST_CARE
            ),
            DataError::EmptySpan { person } => {
                write!(f, "a span in {person}'s schedule lasts no hours")
            }
            DataError::RoadNeedsTwoEnds { person } => {
                write!(
                    f,
                    "a travel span in {person}'s schedule names one end of the road and not the other"
                )
            }
            DataError::BadTree { person, problem } => {
                write!(f, "{person}'s dialogue tree is not valid: {problem}")
            }
            DataError::DuplicateSprite { person, sprite } => {
                write!(f, "{person} has two sprites named \"{sprite}\"")
            }
            DataError::QuestFile { file, problem } => {
                write!(f, "the quest file \"{file}.ron\": {problem}")
            }
            DataError::PeopleFile { file, error } => {
                write!(f, "the people file \"{file}.ron\": {error}")
            }
            DataError::FileKeyMismatch { file, key } => {
                write!(
                    f,
                    "the people file \"{file}.ron\" holds the person \"{key}\"; the file must be named \"{key}.ron\""
                )
            }
            DataError::NoSheet(key) => write!(f, "{key} has no character sheet"),
            DataError::FactionsParse(message) => {
                write!(f, "the factions file could not be read: {message}")
            }
            DataError::DuplicateFaction(key) => {
                write!(f, "two factions share the key \"{key}\"")
            }
            DataError::BadFactionKey(key) => write!(
                f,
                "the faction key \"{key}\" is not valid: use lower-case letters, digits, _ and -"
            ),
            DataError::BlankFactionName(key) => write!(f, "the faction \"{key}\" has no name"),
            DataError::NoPlayerFaction => {
                write!(f, "the factions file has no \"player\" faction")
            }
            DataError::PlayerJoinable => write!(f, "the \"player\" faction cannot be joinable"),
            DataError::UnknownFaction { owner, key } => write!(
                f,
                "{owner} names a faction \"{key}\" that is not in the factions file"
            ),
            DataError::HostilityOutOfRange {
                from,
                toward,
                index,
            } => write!(
                f,
                "the hostility of \"{from}\" toward \"{toward}\" is {index}, not from 0 to 100"
            ),
            DataError::UnknownHead { faction, person } => write!(
                f,
                "the head of \"{faction}\" is \"{person}\", who is not in the world"
            ),
            DataError::HeadNotMember { faction, person } => write!(
                f,
                "the head of \"{faction}\" is \"{person}\", who is not a member"
            ),
            DataError::FactionProblem { faction, problem } => {
                write!(f, "the faction \"{faction}\": {problem}")
            }
            DataError::DuplicateRegion(key) => write!(f, "two regions share the key \"{key}\""),
            DataError::BadRegionKey(key) => write!(
                f,
                "the region key \"{key}\" is not valid: use lower-case letters, digits, _ and -"
            ),
            DataError::BlankRegionName(key) => write!(f, "the region \"{key}\" has no name"),
            DataError::UnknownRegion { place, region } => write!(
                f,
                "\"{place}\" is in a region \"{region}\" that is not in the list of regions"
            ),
            DataError::BlankCrossingKey { from, to } => write!(
                f,
                "a crossing on the road between \"{from}\" and \"{to}\" has no key"
            ),
            DataError::DuplicateCrossing(key) => {
                write!(f, "two crossings share the key \"{key}\"")
            }
            DataError::CrossingPastRoadEnd(key) => {
                write!(f, "the crossing \"{key}\" is further along than its road is long")
            }
            DataError::NoCrossingModes(key) => {
                write!(f, "the crossing \"{key}\" lists no travel modes")
            }
            DataError::NoLeagues { from, to } => {
                write!(
                    f,
                    "the road between \"{from}\" and \"{to}\" must be longer than 0 leagues"
                )
            }
            DataError::BadEncounterChance { from, to, chance } => write!(
                f,
                "the road between \"{from}\" and \"{to}\" has an encounter chance of {chance}, over 100"
            ),
            DataError::BadPlaceKey(key) => write!(
                f,
                "the place key \"{key}\" is not valid: use lower-case letters, digits and -"
            ),
            DataError::BadSiteKey { place, site } => write!(
                f,
                "the site key \"{site}\" in \"{place}\" is not valid: use lower-case letters, digits and -"
            ),
            DataError::NoRoadForLeg { person, from, to } => write!(
                f,
                "a travel span in {person}'s schedule walks from \"{from}\" to \"{to}\", but no road joins them"
            ),
            DataError::LegNotToPlace { person } => write!(
                f,
                "a travel span in {person}'s schedule is not in the place its road leads to"
            ),
            DataError::SiteOnTheRoad { person } => write!(
                f,
                "a span in {person}'s schedule names both a site and a road: someone on the road is at no site"
            ),
            DataError::LayoutParse(message) => {
                write!(f, "the map layout file could not be read: {message}")
            }
            DataError::TownForUnknownPlace(key) => {
                write!(f, "a town grid names a place \"{key}\" that is not in the file")
            }
            DataError::DuplicateTown(key) => write!(f, "\"{key}\" has two town grids"),
            DataError::TownWithoutSites(key) => {
                write!(f, "\"{key}\" has a town grid but no sites")
            }
            DataError::BadTownShape { place, problem } => {
                write!(f, "the town grid of \"{place}\" is not one rectangle: {problem}")
            }
            DataError::BadTownCell {
                place,
                layer,
                x,
                y,
                found,
            } => write!(
                f,
                "the {layer} layer of \"{place}\" has {found:?} at ({x}, {y}), which it does not use"
            ),
            DataError::UnplacedSite { place, site } => {
                write!(f, "the site \"{site}\" has no cell on the town grid of \"{place}\"")
            }
            DataError::UnknownTownSite { place, site } => write!(
                f,
                "the town grid of \"{place}\" places a site \"{site}\" the place does not have"
            ),
            DataError::SiteOffGrid { place, site } => {
                write!(f, "the site \"{site}\" is off the town grid of \"{place}\"")
            }
            DataError::SiteNotWalkable { place, site } => write!(
                f,
                "the site \"{site}\" in \"{place}\" stands on a cell no one can stand on"
            ),
            DataError::SiteUnreachable { place, site } => write!(
                f,
                "no walk from a gate of \"{place}\" reaches the site \"{site}\""
            ),
        }
    }
}

impl std::error::Error for DataError {}
