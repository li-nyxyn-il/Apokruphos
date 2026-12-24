//! The Location & schedule tab: where the person starts, whether they
//! join the party, the round they walk, and the timeline: their round as a
//! bar, a scrubber over the day a new game starts on, and where everyone
//! is at the scrubbed hour.

use super::schedule::{
    everyone_at, post_from_schedule, road_legs, scrub_hours, set_road_leg, span_at, span_where,
    start_of_day, Where,
};
use super::widgets::{enum_combo, faction_combo, key_combo};
use super::EditorContext;
use bevy_egui::egui;
use varif_core::cares::MOST_CARE;
use varif_core::faction::MAX_HOSTILITY;
use varif_core::{Act, Care, FactionId, PersonFile, Reason, Shunned, SpanData, HOURS_PER_DAY};

use crate::reason_combo::reason_combo;

/// Draws the tab. `scrub` is the scrubber, in hours from the start of the
/// day a new game starts on; `others` is everyone else in the list. Gives
/// the key of a person whose name was clicked, to open them.
pub fn ui(
    ui: &mut egui::Ui,
    file: &mut PersonFile,
    context: &EditorContext,
    scrub: &mut u64,
    others: &[PersonFile],
) -> Option<String> {
    ui.heading("Starting place");
    egui::Grid::new("location_grid")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Place");
            if place_combo(ui, "start_place", &mut file.at, context) {
                file.site = first_site(context, &file.at);
            }
            ui.end_row();
            ui.label("Site");
            key_combo(
                ui,
                "start_site",
                &mut file.site,
                &sites_of(context, &file.at),
            );
            ui.end_row();
        });
    if sites_of(context, &file.at).is_empty() {
        ui.weak("This place has no sites.");
    }
    ui.checkbox(&mut file.in_party, "In the party");
    ui.checkbox(&mut file.noncombatant, "Never fights");
    ui.checkbox(&mut file.recruitable, "Recruitable");
    reason_editor(ui, &mut file.follows_for, context);
    cares_editor(ui, &mut file.cares);
    shunned_editor(ui, &mut file.shunned_by, context);
    forgets_editor(ui, &mut file.forgets);
    ui.checkbox(&mut file.essential, "Nobody may kill them");

    ui.separator();
    ui.heading("Schedule");
    let total: u64 = file
        .schedule
        .spans
        .iter()
        .map(|span| u64::from(span.hours))
        .sum();
    ui.label(format!("Round: {}", cycle_label(total)));

    let count = file.schedule.spans.len();
    let mut remove = None;
    let mut shift: Option<(usize, isize)> = None;
    for (index, span) in file.schedule.spans.iter_mut().enumerate() {
        ui.push_id(index, |ui| {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("Span {}", index + 1));
                    if ui.add_enabled(index > 0, egui::Button::new("Up")).clicked() {
                        shift = Some((index, -1));
                    }
                    if ui
                        .add_enabled(index + 1 < count, egui::Button::new("Down"))
                        .clicked()
                    {
                        shift = Some((index, 1));
                    }
                    if ui.button("Delete").clicked() {
                        remove = Some(index);
                    }
                });
                span_fields(ui, span, context);
            });
        });
    }
    if let Some(index) = remove {
        file.schedule.spans.remove(index);
    }
    if let Some((index, delta)) = shift {
        move_span(&mut file.schedule.spans, index, delta);
    }
    if ui.button("Add span").clicked() {
        file.schedule
            .spans
            .push(new_span(context, &file.at, file.site.clone()));
    }

    ui.separator();
    timeline(ui, file, context, scrub, others)
}

/// The timeline: the round as a bar, the scrubber, the post the schedule
/// asks for, and everyone at the scrubbed hour.
fn timeline(
    ui: &mut egui::Ui,
    file: &mut PersonFile,
    context: &EditorContext,
    scrub: &mut u64,
    others: &[PersonFile],
) -> Option<String> {
    ui.heading("Timeline");
    let day = start_of_day(context.start_hour);
    let reach = scrub_hours(&file.schedule.spans);
    *scrub = (*scrub).min(reach - 1);
    round_bar(ui, &file.schedule.spans, day, reach, *scrub, context);
    ui.horizontal(|ui| {
        ui.add(
            egui::Slider::new(scrub, 0..=reach - 1)
                .show_value(false)
                .trailing_fill(true),
        );
        ui.label(moment_label(*scrub));
    });

    // The post a new game starts them at, from the schedule.
    let post = post_from_schedule(file, context.start_hour);
    let set = match &post {
        Ok((place, site)) if *place == file.at && *site == file.site => {
            ui.weak("Their post is where the schedule puts them when a new game starts.");
            None
        }
        Ok((place, site)) => {
            let to = where_label(
                &Where::At {
                    place: place.clone(),
                    site: site.clone(),
                },
                context,
            );
            ui.button("Set post from schedule")
                .on_hover_text(format!(
                    "Where the schedule puts them when a new game starts: {to}."
                ))
                .clicked()
                .then(|| (place.clone(), site.clone()))
        }
        Err(reason) => {
            ui.add_enabled(false, egui::Button::new("Set post from schedule"))
                .on_disabled_hover_text(reason.as_str());
            None
        }
    };
    if let Some((place, site)) = set {
        file.at = place;
        file.site = site;
    }

    ui.add_space(6.0);
    ui.strong(format!("Everyone at {}", moment_label(*scrub)));
    let mut open = None;
    let names = |key: &str| {
        others
            .iter()
            .chain(std::iter::once(&*file))
            .find(|person| person.key == key)
            .map_or_else(|| key.to_string(), |person| person.name.clone())
    };
    let groups = everyone_at(others.iter().chain(std::iter::once(&*file)), day + *scrub);
    for (at, keys) in groups {
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{}:", where_label(&at, context)));
            for key in keys {
                if key == file.key {
                    ui.strong(names(&key));
                } else if ui.link(names(&key)).clicked() {
                    open = Some(key);
                }
            }
        });
    }
    open
}

/// "Day 1, 14:00": the scrubbed hour, counting the day a new game starts
/// on as day 1.
pub fn moment_label(scrub: u64) -> String {
    let per_day = u64::from(HOURS_PER_DAY);
    format!("Day {}, {:02}:00", scrub / per_day + 1, scrub % per_day)
}

/// Where someone is, in words: place and site names, a road, or the party.
pub fn where_label(at: &Where, context: &EditorContext) -> String {
    let place_name = |key: &str| {
        context
            .places
            .iter()
            .find(|(place, _, _)| place == key)
            .map_or_else(|| key.to_string(), |(_, name, _)| name.clone())
    };
    match at {
        Where::At { place, site } => {
            let site_name = site.as_ref().map(|site| {
                sites_of(context, place)
                    .into_iter()
                    .find(|(key, _)| key == site)
                    .map_or_else(|| site.clone(), |(_, name)| name)
            });
            match site_name {
                Some(site) => format!("{}, {site}", place_name(place)),
                None => place_name(place),
            }
        }
        Where::Road { from, to } => {
            format!(
                "On the road from {} to {}",
                place_name(from),
                place_name(to)
            )
        }
        Where::Party => "With the party".to_string(),
    }
}

/// The round from `day` for `reach` hours as a bar: a block for each run of
/// hours in one span, coloured by where it is, with a cursor at `scrub`.
fn round_bar(
    ui: &mut egui::Ui,
    spans: &[SpanData],
    day: u64,
    reach: u64,
    scrub: u64,
    context: &EditorContext,
) {
    let width = ui.available_width().max(120.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 28.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
    let x = |hour: u64| rect.left() + rect.width() * hour as f32 / reach as f32;
    for (start, end, index) in runs(spans, day, reach) {
        let block = egui::Rect::from_min_max(
            egui::pos2(x(start), rect.top()),
            egui::pos2(x(end), rect.bottom()),
        )
        .shrink2(egui::vec2(0.5, 0.0));
        let at = span_where(&spans[index]);
        painter.rect_filled(block, 2.0, colour_of(&at));
        let label = match &at {
            Where::At {
                site: Some(site), ..
            } => site.clone(),
            Where::At { place, .. } => place.clone(),
            Where::Road { .. } => "road".to_string(),
            Where::Party => String::new(),
        };
        if block.width() > 8.0 * label.len() as f32 {
            painter.text(
                block.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(12.0),
                egui::Color32::BLACK,
            );
        }
        ui.interact(
            block,
            ui.id().with(("round_block", start)),
            egui::Sense::hover(),
        )
        .on_hover_text(format!(
            "{} to {}: {}",
            moment_label(start),
            moment_label(end),
            where_label(&at, context)
        ));
    }
    let cursor = x(scrub) + (x(scrub + 1) - x(scrub)) / 2.0;
    painter.line_segment(
        [
            egui::pos2(cursor, rect.top()),
            egui::pos2(cursor, rect.bottom()),
        ],
        egui::Stroke::new(2.0, egui::Color32::from_rgb(220, 40, 40)),
    );
}

/// The runs of hours from `day` for `reach` hours that one span covers, as
/// (first hour, hour after the last, span index), in hours from `day`.
pub fn runs(spans: &[SpanData], day: u64, reach: u64) -> Vec<(u64, u64, usize)> {
    let mut runs: Vec<(u64, u64, usize)> = Vec::new();
    for hour in 0..reach {
        let Some(at) = span_at(spans, day + hour) else {
            continue;
        };
        match runs.last_mut() {
            Some(run) if run.2 == at.index && run.1 == hour => run.1 = hour + 1,
            _ => runs.push((hour, hour + 1, at.index)),
        }
    }
    runs
}

/// A steady colour for where a block is: by place, roads grey.
fn colour_of(at: &Where) -> egui::Color32 {
    let key = match at {
        Where::At { place, .. } => place.as_str(),
        Where::Road { .. } => return egui::Color32::from_gray(150),
        Where::Party => return egui::Color32::from_gray(200),
    };
    // FNV-1a, so a place keeps its colour from run to run.
    let mut hash: u32 = 0x811C_9DC5;
    for byte in key.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    let channel = |shift: u32| 140 + ((hash >> shift) & 0x5F) as u8;
    egui::Color32::from_rgb(channel(0), channel(8), channel(16))
}

fn span_fields(ui: &mut egui::Ui, span: &mut SpanData, context: &EditorContext) {
    egui::Grid::new("span_grid")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Hours");
            ui.add(egui::DragValue::new(&mut span.hours).range(1..=9999));
            ui.end_row();
            ui.label("Place");
            if place_combo(ui, "span_place", &mut span.place, context) {
                span.site = first_site(context, &span.place);
            }
            ui.end_row();
            ui.label("Site");
            key_combo(
                ui,
                "span_site",
                &mut span.site,
                &sites_of(context, &span.place),
            );
            ui.end_row();
            ui.label("Road");
            road_combo(ui, span, context);
            ui.end_row();
        });
}

/// What they follow the player for, and where to when it is their own road.
fn reason_editor(ui: &mut egui::Ui, reason: &mut Option<Reason>, context: &EditorContext) {
    ui.horizontal(|ui| {
        ui.label("Follows for");
        reason_combo(ui, reason, || {
            context
                .places
                .first()
                .map_or_else(String::new, |p| p.0.clone())
        });
        if let Some(Reason::OwnRoad { to }) = reason {
            place_combo(ui, "own_road_to", to, context);
        }
        if let Some(Reason::FarRoad { to }) = reason {
            let mut name = to.take().unwrap_or_default();
            ui.add(egui::TextEdit::singleline(&mut name).hint_text("They won't say where"));
            *to = Some(name).filter(|name| !name.is_empty());
        }
    });
}

/// What moves their regard for the player, a row for each act.
fn cares_editor(ui: &mut egui::Ui, cares: &mut Vec<Care>) {
    ui.label("Cares about");
    let mut gone = None;
    for (row, care) in cares.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            enum_combo(ui, ("care", row), &mut care.act, &Act::ALL, Act::name);
            ui.add(egui::DragValue::new(&mut care.by).range(-MOST_CARE..=MOST_CARE));
            if ui.small_button("Remove").clicked() {
                gone = Some(row);
            }
        });
    }
    if let Some(row) = gone {
        cares.remove(row);
    }
    let left = |act: &Act| cares.iter().all(|care| care.act != *act);
    let next = Act::ALL.into_iter().find(left);
    if let Some(act) = next.filter(|_| ui.small_button("Add one").clicked()) {
        cares.push(Care { act, by: 5 });
    }
}

/// Who thinks less of the player for travelling with them, a row for each.
fn shunned_editor(ui: &mut egui::Ui, shunned: &mut Vec<Shunned>, context: &EditorContext) {
    ui.label("Travelling with them costs standing with");
    let mut gone = None;
    for (row, cost) in shunned.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            faction_combo(ui, ("shunned", row), &mut cost.faction, &context.factions);
            ui.add(egui::DragValue::new(&mut cost.by).range(1..=MAX_HOSTILITY));
            if ui.small_button("Remove").clicked() {
                gone = Some(row);
            }
        });
    }
    if let Some(row) = gone {
        shunned.remove(row);
    }
    if ui.small_button("Add a faction").clicked() {
        shunned.push(Shunned {
            faction: FactionId::ECUMENCI,
            by: 15,
        });
    }
}

/// The flags they lose each time they sleep.
fn forgets_editor(ui: &mut egui::Ui, forgets: &mut Vec<String>) {
    ui.label("Forgets when they sleep (flags)");
    let mut gone = None;
    for (row, flag) in forgets.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.text_edit_singleline(flag);
            if ui.small_button("Remove").clicked() {
                gone = Some(row);
            }
        });
    }
    if let Some(row) = gone {
        forgets.remove(row);
    }
    if ui.small_button("Add a flag").clicked() {
        forgets.push(String::new());
    }
}

/// A dropdown over the world's places. True when the choice changed.
fn place_combo(ui: &mut egui::Ui, id: &str, place: &mut String, context: &EditorContext) -> bool {
    let shown = context
        .places
        .iter()
        .find(|(key, _, _)| key == place)
        .map_or_else(|| place.clone(), |(_, name, _)| name.clone());
    let before = place.clone();
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            for (key, name, _) in &context.places {
                ui.selectable_value(place, key.clone(), name);
            }
        });
    *place != before
}

/// A dropdown over the world's roads, each way, for a travel span. The
/// span ends where its road does.
fn road_combo(ui: &mut egui::Ui, span: &mut SpanData, context: &EditorContext) {
    let name = |key: &str| {
        context
            .places
            .iter()
            .find(|(place, _, _)| place == key)
            .map_or_else(|| key.to_string(), |(_, name, _)| name.clone())
    };
    let label = |(from, to): &(String, String)| format!("{} to {}", name(from), name(to));
    let current = span.road_from.clone().zip(span.road_to.clone());
    let mut chosen = current.clone();
    egui::ComboBox::from_id_salt("span_road")
        .selected_text(
            current
                .as_ref()
                .map_or_else(|| "Not travelling".to_string(), label),
        )
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut chosen, None, "Not travelling");
            for leg in road_legs(&context.roads) {
                let text = label(&leg);
                ui.selectable_value(&mut chosen, Some(leg), text);
            }
        });
    if chosen != current {
        set_road_leg(span, chosen);
    }
}

/// The sites of one place, as (key, name). Empty for an unknown place.
fn sites_of(context: &EditorContext, place: &str) -> Vec<(String, String)> {
    context
        .places
        .iter()
        .find(|(key, _, _)| key == place)
        .map(|(_, _, sites)| sites.clone())
        .unwrap_or_default()
}

/// The site to stand at on arriving in `place`: its first, or none if it
/// has no sites. The loader refuses a sited place with no site named.
pub fn first_site(context: &EditorContext, place: &str) -> Option<String> {
    sites_of(context, place)
        .into_iter()
        .next()
        .map(|(key, _)| key)
}

/// A new span of one hour, standing where the person starts.
fn new_span(context: &EditorContext, place: &str, site: Option<String>) -> SpanData {
    SpanData {
        hours: 1,
        place: place.to_string(),
        site: site.or_else(|| first_site(context, place)),
        road_from: None,
        road_to: None,
    }
}

/// Swaps the span at `index` with its neighbour `delta` away. Returns
/// false and changes nothing when there is no such neighbour.
pub fn move_span(spans: &mut [SpanData], index: usize, delta: isize) -> bool {
    let Some(other) = index.checked_add_signed(delta) else {
        return false;
    };
    if index >= spans.len() || other >= spans.len() {
        return false;
    }
    spans.swap(index, other);
    true
}

/// The round's length as "30 hours (1 day 6 hours)".
pub fn cycle_label(hours: u64) -> String {
    fn plural(count: u64, unit: &str) -> String {
        format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
    }
    if hours == 0 {
        return "No timed round".to_string();
    }
    let per_day = u64::from(HOURS_PER_DAY);
    let (days, rest) = (hours / per_day, hours % per_day);
    if days == 0 {
        return plural(hours, "hour");
    }
    let mut parts = vec![plural(days, "day")];
    if rest > 0 {
        parts.push(plural(rest, "hour"));
    }
    format!("{} ({})", plural(hours, "hour"), parts.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::logic::{people_from, TEST_MAIN};
    use varif_core::{
        check_person_file, load_world_with, Effect, EffectKind, EffectPayload, Item, ItemType,
    };

    fn span(hours: u32) -> SpanData {
        SpanData {
            hours,
            ..SpanData::default()
        }
    }

    fn hours_of(spans: &[SpanData]) -> Vec<u32> {
        spans.iter().map(|span| span.hours).collect()
    }

    #[test]
    fn cycle_label_reads_in_hours_and_days() {
        assert_eq!(cycle_label(0), "No timed round");
        assert_eq!(cycle_label(1), "1 hour");
        assert_eq!(cycle_label(5), "5 hours");
        assert_eq!(cycle_label(24), "24 hours (1 day)");
        assert_eq!(cycle_label(30), "30 hours (1 day 6 hours)");
        assert_eq!(cycle_label(49), "49 hours (2 days 1 hour)");
        assert_eq!(cycle_label(48), "48 hours (2 days)");
    }

    #[test]
    fn spans_move_and_stop_at_the_ends() {
        let mut spans = vec![span(1), span(2), span(3)];
        assert!(move_span(&mut spans, 1, -1));
        assert_eq!(hours_of(&spans), [2, 1, 3]);
        assert!(move_span(&mut spans, 1, 1));
        assert_eq!(hours_of(&spans), [2, 3, 1]);
        assert!(!move_span(&mut spans, 0, -1));
        assert!(!move_span(&mut spans, 2, 1));
        assert!(!move_span(&mut spans, 9, 1));
        assert_eq!(hours_of(&spans), [2, 3, 1]);
    }

    fn context() -> EditorContext {
        EditorContext::from_world(&load_world_with(TEST_MAIN, None, &[]).unwrap())
    }

    fn cast() -> Vec<PersonFile> {
        people_from(TEST_MAIN, None, &[]).unwrap()
    }

    /// Draws the tab for `key`, headless, and gives what it asked to open.
    fn draw(person: &mut PersonFile, scrub: &mut u64) -> Option<String> {
        let context = context();
        let others: Vec<PersonFile> = cast().into_iter().filter(|p| p.key != person.key).collect();
        let ctx = egui::Context::default();
        let mut open = None;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            open = super::ui(ui, person, &context, scrub, &others);
        });
        output.textures_delta.clear();
        open
    }

    /// Drawing changes no one and opens nothing; a scrubber past the end of
    /// the round is brought back inside it.
    #[test]
    fn the_timeline_draws_without_changing_anyone() {
        for mut person in cast() {
            let before = person.clone();
            let mut scrub = 14;
            assert_eq!(draw(&mut person, &mut scrub), None);
            assert_eq!(person, before, "{}", before.key);
            assert_eq!(scrub, 14);
        }

        let mut bren = cast().into_iter().find(|p| p.key == "bren").unwrap();
        let mut scrub = 500;
        draw(&mut bren, &mut scrub);
        assert_eq!(scrub, 23);
    }

    #[test]
    fn the_bar_is_cut_where_the_span_changes() {
        let bren = cast().into_iter().find(|p| p.key == "bren").unwrap();
        let day = start_of_day(context().start_hour);
        // Farms 10 hours, the inn 6, the market 8, from the day's start.
        assert_eq!(
            runs(&bren.schedule.spans, day, 24),
            vec![(0, 10, 0), (10, 16, 1), (16, 24, 2)]
        );
        assert!(runs(&[], day, 24).is_empty());
    }

    #[test]
    fn hours_and_places_read_as_words() {
        let context = context();
        assert_eq!(moment_label(0), "Day 1, 00:00");
        assert_eq!(moment_label(37), "Day 2, 13:00");
        let inn = Where::At {
            place: "yhlgrym".to_string(),
            site: Some("inn".to_string()),
        };
        assert_eq!(where_label(&inn, &context), "Yhlgrym, Inn");
        let road = Where::Road {
            from: "falls".to_string(),
            to: "yhlgrym".to_string(),
        };
        assert_eq!(
            where_label(&road, &context),
            "On the road from Hylvynhani Falls to Yhlgrym"
        );
    }

    #[test]
    fn first_site_follows_the_place() {
        let context = context();
        let (sited, _, sites) = context
            .places
            .iter()
            .find(|(_, _, sites)| !sites.is_empty())
            .unwrap();
        assert_eq!(first_site(&context, sited), Some(sites[0].0.clone()));
        assert_eq!(first_site(&context, "nowhere"), None);
        if let Some((siteless, _, _)) = context.places.iter().find(|(_, _, s)| s.is_empty()) {
            assert_eq!(first_site(&context, siteless), None);
        }
    }

    #[test]
    fn bren_with_a_seal_and_an_extra_span_passes_the_check() {
        let context = context();
        let mut bren = people_from(TEST_MAIN, None, &[])
            .unwrap()
            .into_iter()
            .find(|person| person.key == "bren")
            .unwrap();
        let mut seal = Item::supply(ItemType::Goods, 1);
        seal.name = "Seal".to_string();
        seal.effects.push(Effect {
            kind: EffectKind::Consumed,
            payload: EffectPayload::RestoreHealth { amount: 5 },
        });
        bren.sheet.as_mut().unwrap().inventory.push(seal);
        let mut extra = new_span(&context, &bren.at, bren.site.clone());
        extra.hours = 4;
        bren.schedule.spans.push(extra);

        check_person_file(TEST_MAIN, None, &[], &bren).unwrap();
    }
}
