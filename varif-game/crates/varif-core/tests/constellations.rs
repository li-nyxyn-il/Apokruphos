//! The constellations file: the figures the view draws in the night sky.

use varif_core::{
    parse_constellations, Akstada, ConstellationsError, Minor, Tier, CONSTELLATIONS_FORMAT,
};

const FILE: &str = include_str!("../../../data/render/constellations.ron");

/// What is said of the file with `from` changed to `to`, once.
fn error(from: &str, to: &str) -> String {
    assert!(FILE.contains(from), "{from}");
    parse_constellations(&FILE.replacen(from, to, 1))
        .unwrap_err()
        .to_string()
}

/// A minor constellation with these stars and edges, put in the file.
fn with_lantern(stars: &str, edges: &str) -> String {
    let lantern = format!(
        "minors: {{\"the Lantern\": (title: \"The Lantern\", note: \"\", \
         angular_radius_deg: 5.0, stars: [{stars}], edges: [{edges}])}}"
    );
    assert!(FILE.contains("minors: {}"));
    FILE.replacen("minors: {}", &lantern, 1)
}

const TWO_STARS: &str = "(u: 0.0, v: 0.5, tier: 2), (u: 0.0, v: -0.5, tier: 1)";

#[test]
fn all_twenty_one_akstada_are_drawn() {
    let constellations = parse_constellations(FILE).unwrap();
    assert_eq!(constellations.background_stars, 3000);
    for akstada in Akstada::ALL {
        let figure = constellations.major(akstada);
        assert!(!figure.title.is_empty(), "{akstada:?}");
        assert!(!figure.note.is_empty(), "{akstada:?}");
        assert!(!figure.edges.is_empty(), "{akstada:?}");
        // One bright star at the least, to find it by.
        assert!(
            figure.stars.iter().any(|star| star.tier == Tier::Primary),
            "{akstada:?}"
        );
    }
    // Each is under its own key: spot checks against Iyve's table.
    assert_eq!(constellations.major(Akstada::Bastion).stars.len(), 6);
    assert_eq!(constellations.major(Akstada::Wall).stars.len(), 12);
    assert_eq!(constellations.major(Akstada::BloodSage).edges.len(), 13);
}

#[test]
fn the_chisel_hangs_blade_down_and_can_be_turned_up() {
    let constellations = parse_constellations(FILE).unwrap();
    let chisel = constellations.major(Akstada::Chisel);
    assert_eq!(chisel.title, "Creation's Chisel");
    assert_eq!((chisel.stars.len(), chisel.edges.len()), (8, 8));
    assert_eq!(chisel.variants["blade_up"], 0.0);
    assert_eq!(chisel.variants["blade_down"], 180.0);
    assert_eq!(chisel.rest_deg, 180.0);
    // The rest hang as they are drawn.
    assert_eq!(constellations.major(Akstada::Dragon).rest_deg, 0.0);
    assert!(constellations.major(Akstada::Dragon).variants.is_empty());
}

#[test]
fn the_forgotten_keeps_its_lost_crown_star() {
    let constellations = parse_constellations(FILE).unwrap();
    let forgotten = constellations.major(Akstada::Forgotten);
    assert_eq!(forgotten.stars.len(), 9);
    assert!(forgotten.edges.iter().all(|&(a, b)| a != 8 && b != 8));
}

#[test]
fn a_minor_constellation_is_there_once_it_is_drawn() {
    let bare = parse_constellations(FILE).unwrap();
    assert!(Minor::all().all(|minor| bare.minor(minor).is_none()));

    let drawn = parse_constellations(&with_lantern(TWO_STARS, "(0, 1)")).unwrap();
    assert_eq!(drawn.minor(Minor(0)).unwrap().title, "The Lantern");
    assert!(drawn.minor(Minor(1)).is_none());
}

#[test]
fn a_wrong_name_is_refused() {
    assert_eq!(
        error("\"Hare\": (", "\"Rabbit\": ("),
        "no Akstada is called \"Rabbit\""
    );
    let text = with_lantern(TWO_STARS, "").replacen("\"the Lantern\"", "\"the Lamp\"", 1);
    assert_eq!(
        parse_constellations(&text),
        Err(ConstellationsError::UnknownMinor("the Lamp".to_string()))
    );
}

#[test]
fn a_missing_akstada_is_refused() {
    // Checked out on Windows, the file's lines end in "\r\n".
    let file = FILE.replace("\r\n", "\n");
    let from = file.find("        \"Hare\": (").unwrap();
    let to = file.find("    },\n    // By their names").unwrap();
    let without = format!("{}{}", &file[..from], &file[to..]);
    assert_eq!(
        parse_constellations(&without),
        Err(ConstellationsError::MissingMajor(Akstada::Hare))
    );
}

#[test]
fn a_figure_that_cannot_be_drawn_is_refused_by_name() {
    let refused = |stars: &str, edges: &str| {
        parse_constellations(&with_lantern(stars, edges))
            .unwrap_err()
            .to_string()
    };
    assert_eq!(
        refused("(u: 1.01, v: 0.0, tier: 1)", ""),
        "the Lantern: star 0 must have u and v from -1 to 1"
    );
    assert_eq!(
        refused("(u: 0.0, v: NaN, tier: 1)", ""),
        "the Lantern: star 0 must have u and v from -1 to 1"
    );
    assert_eq!(
        refused("(u: 0.0, v: 0.0, tier: 3)", ""),
        "the Lantern: star 0 has tier 3, but a tier is 1 or 2"
    );
    assert_eq!(
        refused(TWO_STARS, "(0, 2)"),
        "the Lantern: edge (0, 2) needs a star it does not have"
    );
    assert_eq!(
        refused(TWO_STARS, "(1, 1)"),
        "the Lantern: edge (1, 1) joins a star to itself"
    );
    assert_eq!(
        refused(TWO_STARS, "(0, 1), (1, 0)"),
        "the Lantern: edge (1, 0) joins two stars already joined"
    );
    assert_eq!(refused("", ""), "the Lantern: has no stars");
    assert_eq!(
        error("angular_radius_deg: 7.0", "angular_radius_deg: 0.0"),
        "Thief: angular_radius_deg must be more than 0 and at most 20"
    );
    assert_eq!(
        error("\"blade_up\": 0.0", "\"blade_up\": inf"),
        "Chisel: blade_up must be a turn from -360 to 360 degrees"
    );
}

#[test]
fn a_file_of_another_shape_is_refused() {
    assert_eq!(CONSTELLATIONS_FORMAT, 1);
    assert_eq!(
        error("format: 1", "format: 2"),
        "format 2, but this reads format 1"
    );
    assert!(error("title: \"The Thief\"", "name: \"The Thief\"").contains("name"));
}
