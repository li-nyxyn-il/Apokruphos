//! The models file.

use std::path::Path;

use varif_core::{parse_models, ModelKind, ModelsError};

const FILE: &str = include_str!("../../../data/render/models.ron");

fn listing(line: &str) -> String {
    format!("(format: 1, models: {{ {line} }})")
}

#[test]
fn every_listed_model_is_in_the_assets_and_every_file_is_listed() {
    let models = parse_models(FILE).unwrap();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    assert_eq!(models.asset_problems(&assets), Vec::<String>::new());
    let saber = models.get("item_niaviopti").expect("the saber is listed");
    assert_eq!(saber.kind, ModelKind::HeldItem);
}

#[test]
fn a_missing_file_and_an_unlisted_one_are_both_told_of() {
    let assets = std::env::temp_dir().join(format!("varif-models-{}", std::process::id()));
    std::fs::create_dir_all(assets.join("models")).unwrap();
    std::fs::write(assets.join("models/stray.glb"), "").unwrap();
    std::fs::write(assets.join("models/notes.txt"), "").unwrap();
    let models = parse_models(&listing("\"well\": (kind: Prop)")).unwrap();
    let found = models.asset_problems(&assets);
    std::fs::remove_dir_all(&assets).unwrap();
    assert_eq!(
        found,
        [
            "there is no models/well.glb",
            "models/stray.glb is not listed"
        ]
    );
}

#[test]
fn where_it_is_placed_can_be_left_out() {
    let text = listing("\"a\": (kind: Prop), \"b\": (kind: HeldItem, lift: 0.5, turn: (0, 90, 0))");
    let models = parse_models(&text).unwrap();
    let (a, b) = (models.get("a").unwrap(), models.get("b").unwrap());
    assert_eq!((a.lift, a.turn), (0.0, (0.0, 0.0, 0.0)));
    assert_eq!((b.lift, b.turn), (0.5, (0.0, 90.0, 0.0)));
}

#[test]
fn a_broken_file_is_refused_and_says_why() {
    let error = |text: &str| parse_models(text).unwrap_err();
    assert_eq!(
        error(&FILE.replacen("format: 1", "format: 9", 1)),
        ModelsError::Format(9)
    );
    // A key is a file name, so nothing in it may lead out of the folder.
    for key in ["../saber", "Saber", ""] {
        let text = listing(&format!("\"{key}\": (kind: Prop)"));
        assert_eq!(error(&text), ModelsError::Key(key.into()));
    }
    assert_eq!(
        error(&listing("\"a\": (kind: Prop, lift: inf)")),
        ModelsError::Placing("a".into())
    );
    assert!(matches!(
        error(&listing("\"a\": (kind: Spoon)")),
        ModelsError::Parse(_)
    ));
}
