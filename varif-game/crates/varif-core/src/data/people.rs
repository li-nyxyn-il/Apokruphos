//! The people files: one person each, with their schedules.

use super::*;

fn is_false(value: &bool) -> bool {
    !*value
}

/// One person as a data file writes them, with places and sites named by
/// key. This is the type an editor reads and writes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PersonFile {
    pub key: String,
    pub name: String,
    pub title: String,
    pub at: String,
    /// The key of a site inside `at`, when that place has sites.
    #[serde(default)]
    pub site: Option<String>,
    #[serde(default)]
    pub in_party: bool,
    /// Never fights ([`crate::world::Person::noncombatant`]).
    #[serde(default, skip_serializing_if = "is_false")]
    pub noncombatant: bool,
    #[serde(default)]
    pub recruitable: bool,
    /// Nobody may kill them ([`crate::World::essential`]). For Felydian
    /// alone (Casimir, 22 Dec 2026).
    #[serde(default, skip_serializing_if = "is_false")]
    pub essential: bool,
    /// All the Neck knows them ([`crate::world::Person::renowned`]).
    #[serde(default, skip_serializing_if = "is_false")]
    pub renowned: bool,
    /// What they follow the player for ([`crate::staying`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows_for: Option<Reason>,
    /// What moves their regard for the player ([`crate::cares`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cares: Vec<crate::cares::Care>,
    /// Flags lost each time they sleep ([`crate::world::Person::forgets`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forgets: Vec<String>,
    /// Who thinks less of the player for travelling with them, and by how
    /// much ([`crate::world::Person::shunned_by`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shunned_by: Vec<crate::world::Shunned>,
    /// Buys captives ([`crate::slaver`]).
    #[serde(default, skip_serializing_if = "is_false")]
    pub slaver: bool,
    #[serde(default)]
    pub sheet: Option<Character>,
    #[serde(default)]
    pub dialogue: Vec<DialogueLine>,
    #[serde(default)]
    pub schedule: ScheduleData,
    /// A scripted conversation, used in place of `dialogue`.
    #[serde(default)]
    pub tree: Option<DialogueTree>,
    /// The pictures the tree may show.
    #[serde(default)]
    pub sprites: Vec<Sprite>,
    /// How they travel when they choose their own way. On foot when left
    /// out.
    #[serde(default, skip_serializing_if = "crate::world::is_on_foot")]
    pub travel_mode: TravelMode,
    /// Their own topics: lines that appear while attached or while a flag
    /// is set. A quest's lines for them live in the quest's file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<Topic>,
}

/// A schedule as a data file writes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleData {
    #[serde(default)]
    pub spans: Vec<SpanData>,
}

/// One span of a schedule as a data file writes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpanData {
    pub hours: u32,
    pub place: String,
    #[serde(default)]
    pub site: Option<String>,
    /// The place key the NPC is walking from, when the span is travel.
    #[serde(default)]
    pub road_from: Option<String>,
    /// The place key the NPC is walking toward, when the span is travel.
    #[serde(default)]
    pub road_to: Option<String>,
}

/// Turns schedule keys into ids. A span of zero hours is refused. A travel
/// span names both ends of the road or neither, a road joins those ends, and
/// the span's place is the end it walks toward.
pub(super) fn load_schedule(
    person: &str,
    data: &ScheduleData,
    places: &[Place],
    roads: &[Road],
    lookup: &impl Fn(&str, &str) -> Result<PlaceId, DataError>,
) -> Result<Schedule, DataError> {
    let mut spans = Vec::with_capacity(data.spans.len());
    for span in &data.spans {
        if span.hours == 0 {
            return Err(DataError::EmptySpan {
                person: person.to_string(),
            });
        }
        let place = lookup(&span.place, &format!("{person}'s schedule"))?;
        let site = match span.site.as_deref() {
            Some(key) => {
                let place_data = &places[place.index()];
                Some(
                    place_data
                        .find_site(key)
                        .ok_or_else(|| DataError::UnknownSite {
                            person: person.to_string(),
                            place: place_data.name.clone(),
                            site: key.to_string(),
                        })?,
                )
            }
            None => None,
        };
        let on_the_road = match (&span.road_from, &span.road_to) {
            (None, None) => None,
            (Some(from), Some(to)) => Some(RoadLeg {
                from: lookup(from, &format!("{person}'s schedule"))?,
                to: lookup(to, &format!("{person}'s schedule"))?,
            }),
            _ => {
                return Err(DataError::RoadNeedsTwoEnds {
                    person: person.to_string(),
                })
            }
        };
        if let (Some(leg), Some(from), Some(to)) = (on_the_road, &span.road_from, &span.road_to) {
            if !roads.iter().any(|r| r.joins(leg.from, leg.to)) {
                return Err(DataError::NoRoadForLeg {
                    person: person.to_string(),
                    from: from.clone(),
                    to: to.clone(),
                });
            }
            if place != leg.to {
                return Err(DataError::LegNotToPlace {
                    person: person.to_string(),
                });
            }
            if site.is_some() {
                return Err(DataError::SiteOnTheRoad {
                    person: person.to_string(),
                });
            }
        }
        spans.push(Span {
            hours: span.hours,
            whereabouts: Whereabouts {
                place,
                site,
                on_the_road,
            },
        });
    }
    Ok(Schedule { spans })
}

/// Reads every `*.ron` file in `dir` as a people file: the file name without
/// `.ron` and the text, sorted by name. A folder that is not there gives an
/// empty list, since people files are optional.
pub fn read_people_dir(dir: &Path) -> std::io::Result<Vec<(String, String)>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("ron") || !path.is_file() {
            continue;
        }
        let Some(name) = path.file_stem().and_then(|n| n.to_str()) else {
            continue;
        };
        files.push((name.to_string(), std::fs::read_to_string(&path)?));
    }
    files.sort();
    Ok(files)
}

/// The text of a people file for one person, in pretty RON.
pub fn person_file_text(file: &PersonFile) -> String {
    ron::ser::to_string_pretty(file, ron::ser::PrettyConfig::default())
        .expect("a person file is plain data and always serialises")
}

/// Turns a person in a loaded world back into the key-based shape a data
/// file writes, so the editor can open anyone from the main file.
pub fn person_file_of(world: &World, id: PersonId) -> PersonFile {
    let person = &world.people[id.index()];
    let place_key = |place: PlaceId| world.places[place.index()].key.clone();
    let site_key =
        |place: PlaceId, site: SiteId| world.places[place.index()].sites[site.index()].key.clone();
    let spans = person
        .schedule
        .spans
        .iter()
        .map(|span| {
            let at = &span.whereabouts;
            SpanData {
                hours: span.hours,
                place: place_key(at.place),
                site: at.site.map(|site| site_key(at.place, site)),
                road_from: at.on_the_road.map(|leg| place_key(leg.from)),
                road_to: at.on_the_road.map(|leg| place_key(leg.to)),
            }
        })
        .collect();
    PersonFile {
        key: person.key.clone(),
        name: person.name.clone(),
        title: person.title.clone(),
        at: place_key(person.at),
        site: person.site.map(|site| site_key(person.at, site)),
        in_party: person.in_party,
        noncombatant: person.noncombatant,
        recruitable: person.recruitable,
        essential: world.essential.contains(&person.key),
        renowned: person.renowned,
        follows_for: person.follows_for.clone(),
        cares: person.cares.clone(),
        forgets: person.forgets.clone(),
        shunned_by: person.shunned_by.clone(),
        slaver: person.slaver,
        sheet: person.sheet.clone(),
        dialogue: person.dialogue.clone(),
        schedule: ScheduleData { spans },
        tree: person.tree.clone(),
        sprites: person.sprites.clone(),
        travel_mode: person.travel_mode,
        topics: person.topics.clone(),
    }
}

/// The people files with `file` in place of any of the same key, or added
/// when none has it. The editor tests a person in the world that would
/// result from saving them.
pub(crate) fn with_person_file(
    people: &[(String, String)],
    file: &PersonFile,
) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = people
        .iter()
        .filter(|(name, _)| name != &file.key)
        .cloned()
        .collect();
    all.push((file.key.clone(), person_file_text(file)));
    all
}

/// Loads the main file with `file` saved as a people file, and reports what
/// is wrong. This is the editor's gate before it writes a file.
pub fn check_person_file(
    main: &str,
    factions: Option<&str>,
    people: &[(String, String)],
    file: &PersonFile,
) -> Result<(), DataError> {
    load_world_with(main, factions, &with_person_file(people, file)).map(|_| ())
}
