//! The strategic view in the app: the map pieces and overview, a dot for
//! each place, a line for each road and the party's marker, drawn into the
//! pixel canvas once the title screen is left.
//!
//! The view keeps its own centre, [`MapView`], to the sub-pixel. The world
//! camera is put on whole canvas pixels from it each frame, so nothing is
//! rounded except at render time.

use bevy::camera::Projection;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use varif_core::layout::MapLayout;
use varif_core::{PlaceId, World as VarifWorld};

use super::town::{map_shown, ShownView};
use crate::game::playback::{PlaybackQueue, Shown, Spot};
use crate::game::travel::HudNote;
use crate::game::{GameSet, GameWorld, Mode, WorldGeneration};
use crate::input::PointerGesture;
use crate::render::camera::{
    canvas_to_world, fit_projection, projection_matches, CanvasFit, CanvasSize, WorldCamera,
};
use crate::render::hud::{on_panel, BlocksTaps};
use crate::render::strategic::*;

/// Where the strategic view is looking, in world units, before rounding.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct MapView {
    pub centre: Vec2,
}

pub use crate::game::travel::SelectedPlace;

/// The positions of the places, from `map_layout.ron` unless the app is
/// given another.
#[derive(Resource, Clone, Debug)]
pub struct GameLayout(pub MapLayout);

impl Default for GameLayout {
    fn default() -> Self {
        Self(MapLayout::from_text(MAP_LAYOUT).expect("the built-in map layout reads"))
    }
}

/// The layout file a native build read its layout from. It is watched, so
/// a layout saved from the editor moves the dots in a running game.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Resource, Clone, Debug)]
pub struct LayoutFile {
    pub path: std::path::PathBuf,
    /// When the file was last changed, as last read.
    seen: Option<std::time::SystemTime>,
}

#[cfg(not(target_arch = "wasm32"))]
impl LayoutFile {
    /// Watches `path`, as it stands now: only a later change is read.
    pub fn new(path: std::path::PathBuf) -> LayoutFile {
        let seen = changed_at(&path);
        LayoutFile { path, seen }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn changed_at(path: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
}

/// Reads the layout file again when it has changed. A file that does not
/// read (half written, say) is tried again next frame.
#[cfg(not(target_arch = "wasm32"))]
fn watch_layout_file(mut file: ResMut<LayoutFile>, mut layout: ResMut<GameLayout>) {
    let changed = changed_at(&file.path);
    if changed == file.seen {
        return;
    }
    match MapLayout::read(&file.path) {
        Ok(read) => {
            layout.0 = read;
            file.seen = changed;
        }
        Err(error) => warn!("Could not read {}: {error}", file.path.display()),
    }
}

/// Each place's world point, by place index. Made when the map is laid out.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct PlaceSpots(pub Vec<Vec2>);

impl PlaceSpots {
    /// The world point of a place.
    pub fn of(&self, place: PlaceId) -> Vec2 {
        self.0[place.index()]
    }
}

/// A piece of the full-size map.
#[derive(Component)]
pub struct MapPiece;

/// The overview picture.
#[derive(Component)]
pub struct OverviewPiece;

/// A place's dot.
#[derive(Component)]
pub struct PlaceDot(pub PlaceId);

/// A road's line.
#[derive(Component)]
pub struct RoadLine;

/// The party's marker.
#[derive(Component)]
pub struct PartyMarker;

/// A mark that keeps its size in canvas pixels at every zoom.
#[derive(Component)]
pub struct KeepsSize;

/// A line that keeps its width in canvas pixels at every zoom.
#[derive(Component)]
pub struct KeepsWidth;

/// Where the party is on the map: at its place, or along its road by the
/// fraction walked.
pub fn party_point(world: &VarifWorld, spots: &PlaceSpots) -> Vec2 {
    match &world.journey {
        Some(journey) => {
            let length = journey.length.leagues();
            let fraction = if length > 0.0 {
                (journey.walked.leagues() / length) as f32
            } else {
                0.0
            };
            spots
                .of(journey.from)
                .lerp(spots.of(journey.to), fraction.clamp(0.0, 1.0))
        }
        None => spots.of(world.party_at),
    }
}

/// Where a shown spot is on the map.
pub fn spot_point(spot: Spot, spots: &PlaceSpots) -> Vec2 {
    match spot {
        Spot::Place(place) => spots.of(place),
        Spot::Road { from, to, fraction } => spots.of(from).lerp(spots.of(to), fraction),
    }
}

/// The placeholder HUD's text: where the party is and when, as playback
/// shows it; the selected place; why the last thing asked for did not
/// happen; and how to move about. `in_town` is the town view, which also
/// names the site the party stands at.
pub fn hud_text(
    world: &VarifWorld,
    shown: &Shown,
    selected: Option<PlaceId>,
    note: Option<&str>,
    in_town: bool,
) -> String {
    let name = |place: PlaceId| world.place(place).map_or("?", |place| place.name.as_str());
    let site = |place: PlaceId| {
        let site = world
            .party_site
            .filter(|_| in_town && place == world.party_at)?;
        let site = world.place(place)?.site(site)?;
        Some(format!(", {}", site.name))
    };
    let moment = shown.moment;
    let mut lines = vec![
        match shown.spot {
            Spot::Road { from, to, .. } => {
                format!("On the road from {} to {}", name(from), name(to))
            }
            Spot::Place(place) => {
                format!("At {}{}", name(place), site(place).unwrap_or_default())
            }
        },
        format!("{}, {:02}:{:02}", moment.date, moment.hour, moment.minute),
    ];
    if let Some(place) = selected.and_then(|id| world.place(id)) {
        let region = place
            .region
            .as_ref()
            .and_then(|key| world.region(key))
            .map(|region| format!(", {}", region.name))
            .unwrap_or_default();
        lines.push(format!("Selected: {}{region}", place.name));
    }
    lines.extend(note.map(str::to_string));
    lines.push(if in_town { TOWN_HINT } else { HUD_HINT }.to_string());
    lines.join("\n")
}

/// How to move the map, under the HUD's other lines.
const HUD_HINT: &str = "Drag to pan. Scroll or pinch to zoom. Tap a place.";

/// How to walk the town, under the HUD's other lines.
const TOWN_HINT: &str = "Tap the ground to walk there.";

/// How close to a dot a tap must land, in logical screen pixels: about a
/// fingertip.
const HIT_RADIUS: f32 = 22.0;

/// The placeholder HUD.
#[derive(Component)]
pub struct Hud;

/// The strategic view.
pub struct StrategicViewPlugin;

impl Plugin for StrategicViewPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MapZoom>()
            .init_resource::<MapView>()
            .init_resource::<SelectedPlace>()
            .init_resource::<GameLayout>()
            .add_message::<PointerGesture>()
            .add_systems(
                OnExit(Mode::Title),
                lay_out_map.run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                (
                    rebuild_world_marks,
                    shape_canvas.run_if(map_shown),
                    use_gestures,
                    place_camera.run_if(map_shown),
                    show_zoom,
                    follow_party,
                    colour_dots,
                    update_hud,
                )
                    .chain()
                    .in_set(GameSet::Presentation)
                    .after(crate::game::playback::play)
                    .run_if(resource_exists::<PlaceSpots>)
                    // The canvas image is replaced after this asks for the
                    // tier's shape, so the new picture matches the window.
                    .before(crate::render::camera::resize_canvas),
            );
        #[cfg(not(target_arch = "wasm32"))]
        app.add_systems(
            Update,
            watch_layout_file
                .run_if(resource_exists::<LayoutFile>)
                .before(GameSet::Presentation),
        );
    }
}

/// How the marks look. Placeholders until Iyve's art.
const ROAD_COLOUR: Color = Color::srgb(0.35, 0.24, 0.14);
const DOT_COLOUR: Color = Color::srgb(0.93, 0.87, 0.7);
const SELECTED_COLOUR: Color = Color::srgb(1.0, 0.82, 0.2);
const PARTY_COLOUR: Color = Color::srgb(0.85, 0.18, 0.15);
const RIM_COLOUR: Color = Color::srgb(0.08, 0.06, 0.05);

/// Mark sizes in canvas pixels: a dot with a one-pixel rim, and the
/// party's larger marker.
const DOT_SIDE: f32 = 3.0;
const PARTY_SIDE: f32 = 5.0;

/// Draw order in the canvas.
const PIECE_Z: f32 = 0.0;
const ROAD_Z: f32 = 1.0;
const DOT_Z: f32 = 2.0;
const PARTY_Z: f32 = 3.0;

/// Builds the map when the title screen is left: the picture's pieces and
/// overview, the dots and lines, and the party's marker, with the view on
/// the party.
fn lay_out_map(
    mut commands: Commands,
    game: Res<GameWorld>,
    layout: Res<GameLayout>,
    mut images: ResMut<Assets<Image>>,
    gestures: Option<ResMut<Messages<PointerGesture>>>,
) {
    // The tap that left the title screen is not a tap on the map.
    if let Some(mut gestures) = gestures {
        gestures.clear();
    }
    let world = &game.0;
    let spots = PlaceSpots(
        layout
            .0
            .positions(world)
            .into_iter()
            .map(|(x, y)| map_to_world(Vec2::new(x, y)))
            .collect(),
    );

    match decode_picture(MAP_PICTURE) {
        Ok(picture) => {
            for piece in cut_into_pieces(&picture, PIECE_SIDE) {
                let centre = rect_centre(piece.origin, piece.image.size());
                commands.spawn((
                    Sprite::from_image(images.add(piece.image)),
                    Transform::from_translation(centre.extend(PIECE_Z)),
                    Visibility::Visible,
                    MapPiece,
                ));
            }
            let overview = shrink_nearest(&picture, OVERVIEW_SHRINK);
            let covers = overview.size() * OVERVIEW_SHRINK;
            commands.spawn((
                Sprite {
                    image: images.add(overview),
                    custom_size: Some(covers.as_vec2()),
                    ..default()
                },
                Transform::from_translation(rect_centre(UVec2::ZERO, covers).extend(PIECE_Z)),
                Visibility::Hidden,
                OverviewPiece,
            ));
        }
        Err(error) => error!("{error}"),
    }

    for road in &world.roads {
        let line = segment(spots.of(road.a), spots.of(road.b));
        commands.spawn((
            Sprite::from_color(ROAD_COLOUR, Vec2::new(line.length, 1.0)),
            Transform::from_translation(line.centre.extend(ROAD_Z))
                .with_rotation(Quat::from_rotation_z(line.angle)),
            RoadLine,
            KeepsWidth,
        ));
    }
    for (index, spot) in spots.0.iter().enumerate() {
        commands
            .spawn((
                Sprite::from_color(DOT_COLOUR, Vec2::splat(DOT_SIDE)),
                Transform::from_translation(spot.extend(DOT_Z)),
                PlaceDot(PlaceId(index as u32)),
                KeepsSize,
            ))
            .with_child(rim(DOT_SIDE));
    }
    commands
        .spawn((
            Sprite::from_color(PARTY_COLOUR, Vec2::splat(PARTY_SIDE)),
            Transform::from_translation(party_point(world, &spots).extend(PARTY_Z)),
            PartyMarker,
            KeepsSize,
        ))
        .with_child(rim(PARTY_SIDE));

    commands.spawn((
        Text::new(hud_text(world, &Shown::of(world), None, None, false)),
        TextFont::from_font_size(16.0),
        TextColor(Color::srgb(0.93, 0.9, 0.82)),
        BackgroundColor(Color::srgba(0.02, 0.02, 0.06, 0.75)),
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(8.0),
            top: Val::Px(8.0),
            padding: UiRect::all(Val::Px(6.0)),
            ..default()
        },
        Hud,
        BlocksTaps,
    ));

    commands.insert_resource(MapView {
        centre: clamp_to_map(party_point(world, &spots)),
    });
    commands.insert_resource(spots);
}

/// Where the world camera is put for a view: its centre on whole canvas
/// pixels.
fn camera_point(view: &MapView, zoom: MapZoom) -> Vec2 {
    let scale = zoom.scale();
    (view.centre / scale).round() * scale
}

/// Rebuilds place dots, road lines, party marker and [`PlaceSpots`] when a
/// new world is loaded (`WorldGeneration` bumps) or the layout changes,
/// reusing the decoded map tiles and overview image. A new world puts the
/// view back on the party; a new layout leaves the view where it is.
#[allow(clippy::too_many_arguments)]
fn rebuild_world_marks(
    mut commands: Commands,
    game: Res<GameWorld>,
    layout: Res<GameLayout>,
    generation: Res<WorldGeneration>,
    mut built_for: Local<Option<u32>>,
    mut view: ResMut<MapView>,
    mut selected: ResMut<SelectedPlace>,
    old_roads: Query<Entity, With<RoadLine>>,
    old_dots: Query<Entity, With<PlaceDot>>,
    old_party: Query<Entity, With<PartyMarker>>,
) {
    let current = generation.0;
    if built_for.is_none() {
        *built_for = Some(current);
        return;
    }
    let new_world = *built_for != Some(current);
    if !new_world && !layout.is_changed() {
        return;
    }
    *built_for = Some(current);
    for entity in old_roads.iter().chain(&old_dots).chain(&old_party) {
        commands.entity(entity).despawn();
    }
    let world = &game.0;
    let spots = PlaceSpots(
        layout
            .0
            .positions(world)
            .into_iter()
            .map(|(x, y)| map_to_world(Vec2::new(x, y)))
            .collect(),
    );
    for road in &world.roads {
        let line = segment(spots.of(road.a), spots.of(road.b));
        commands.spawn((
            Sprite::from_color(ROAD_COLOUR, Vec2::new(line.length, 1.0)),
            Transform::from_translation(line.centre.extend(ROAD_Z))
                .with_rotation(Quat::from_rotation_z(line.angle)),
            RoadLine,
            KeepsWidth,
        ));
    }
    for (index, spot) in spots.0.iter().enumerate() {
        commands
            .spawn((
                Sprite::from_color(DOT_COLOUR, Vec2::splat(DOT_SIDE)),
                Transform::from_translation(spot.extend(DOT_Z)),
                PlaceDot(PlaceId(index as u32)),
                KeepsSize,
            ))
            .with_child(rim(DOT_SIDE));
    }
    commands
        .spawn((
            Sprite::from_color(PARTY_COLOUR, Vec2::splat(PARTY_SIDE)),
            Transform::from_translation(party_point(world, &spots).extend(PARTY_Z)),
            PartyMarker,
            KeepsSize,
        ))
        .with_child(rim(PARTY_SIDE));
    if new_world {
        view.centre = clamp_to_map(party_point(world, &spots));
        selected.set_if_neq(SelectedPlace(None));
    }
    commands.insert_resource(spots);
}

/// Pans, zooms and selects from the pointer's gestures.
#[allow(clippy::too_many_arguments)]
fn use_gestures(
    mut gestures: MessageReader<PointerGesture>,
    windows: Query<&Window, With<PrimaryWindow>>,
    fit: Res<CanvasFit>,
    canvas: Res<CanvasSize>,
    spots: Res<PlaceSpots>,
    mut view: ResMut<MapView>,
    mut zoom: ResMut<MapZoom>,
    mut selected: ResMut<SelectedPlace>,
    panels: Query<(&ComputedNode, &UiGlobalTransform, &InheritedVisibility), With<BlocksTaps>>,
    queue: Option<Res<PlaybackQueue>>,
    shown: Option<Res<ShownView>>,
) {
    // In the town view, or while an encounter card is up, gestures are not
    // for the map. They are read here all the same, so none waits to land
    // on the map when it shows again.
    let card_open = queue.is_some_and(|queue| queue.0.card().is_some());
    let Some(window) = windows
        .single()
        .ok()
        .filter(|_| map_shown(shown) && !card_open)
    else {
        gestures.clear();
        return;
    };
    // Logical window pixels to canvas pixels.
    let to_canvas = window.scale_factor() / fit.scale as f32;
    for gesture in gestures.read() {
        // A tap on the HUD is for the HUD.
        if let PointerGesture::Tap { at } = gesture {
            if on_panel(&panels, *at * window.scale_factor()) {
                continue;
            }
        }
        let scale = zoom.scale();
        let world_at = |at: Vec2| {
            fit.window_to_canvas(at * window.scale_factor(), canvas.0)
                .map(|on_canvas| {
                    canvas_to_world(on_canvas, canvas.0, camera_point(&view, *zoom), scale)
                })
        };
        match *gesture {
            PointerGesture::Tap { at } => {
                if let Some(point) = world_at(at) {
                    let radius = HIT_RADIUS * to_canvas * scale;
                    let hit = nearest_within(&spots.0, point, radius);
                    selected.set_if_neq(SelectedPlace(hit.map(|index| PlaceId(index as u32))));
                }
            }
            PointerGesture::Drag { by } => {
                // The map follows the finger, so the view moves the other way.
                let moved = Vec2::new(-by.x, by.y) * to_canvas * scale;
                view.centre = clamp_to_map(view.centre + moved);
            }
            PointerGesture::Zoom { closer, at } => {
                let next = if closer {
                    zoom.closer()
                } else {
                    zoom.further()
                };
                if next != *zoom {
                    let fixed = world_at(at).unwrap_or(view.centre);
                    view.centre = clamp_to_map(zoom_about(view.centre, fixed, scale, next.scale()));
                    *zoom = next;
                }
            }
        }
    }
}

/// Keeps the HUD's text up to date with what playback shows.
#[allow(clippy::too_many_arguments)]
fn update_hud(
    game: Res<GameWorld>,
    queue: Option<Res<PlaybackQueue>>,
    selected: Res<SelectedPlace>,
    note: Option<Res<HudNote>>,
    view: Option<Res<ShownView>>,
    added: Query<(), Added<Hud>>,
    mut huds: Query<&mut Text, With<Hud>>,
) {
    let changed = game.is_changed()
        || selected.is_changed()
        || queue.as_ref().is_some_and(|queue| queue.is_changed())
        || note.as_ref().is_some_and(|note| note.is_changed())
        || view.as_ref().is_some_and(|view| view.is_changed())
        || !added.is_empty();
    if !changed {
        return;
    }
    let shown = queue.map_or_else(|| Shown::of(&game.0), |queue| queue.0.shown);
    let note = note.as_ref().and_then(|note| note.0.as_deref());
    let in_town = !map_shown(view);
    let text = hud_text(&game.0, &shown, selected.0, note, in_town);
    for mut hud in &mut huds {
        if hud.0 != text {
            hud.0 = text.clone();
        }
    }
}

/// A dark square one pixel wider on every side, drawn under a mark.
fn rim(side: f32) -> impl Bundle {
    (
        Sprite::from_color(RIM_COLOUR, Vec2::splat(side + 2.0)),
        Transform::from_xyz(0.0, 0.0, -0.1),
    )
}

/// The Tier 4 canvas, turned to the window's shape.
fn shape_canvas(windows: Query<&Window, With<PrimaryWindow>>, mut canvas: ResMut<CanvasSize>) {
    if let Ok(window) = windows.single() {
        canvas.set_if_neq(CanvasSize(canvas_for_window(window.physical_size())));
    }
}

/// Puts the world camera on the view's centre, rounded to whole canvas
/// pixels, at the zoom's scale.
///
/// The projection is fixed to the canvas. A portrait window would otherwise
/// keep the 480 × 270 projection the canvas was created with, and the map
/// would be stretched into the upright picture.
fn place_camera(
    view: Res<MapView>,
    zoom: Res<MapZoom>,
    canvas: Res<CanvasSize>,
    mut cameras: Query<(&mut Transform, &mut Projection), With<WorldCamera>>,
) {
    let at = camera_point(&view, *zoom);
    let scale = zoom.scale();
    for (mut transform, mut projection) in &mut cameras {
        if transform.translation.truncate() != at {
            transform.translation = at.extend(transform.translation.z);
        }
        if !projection_matches(&projection, canvas.0, scale) {
            fit_projection(&mut projection, canvas.0, scale);
        }
    }
}

/// Shows the pieces or the overview, and keeps marks and lines their size
/// in canvas pixels.
#[allow(clippy::type_complexity)]
fn show_zoom(
    zoom: Res<MapZoom>,
    added: Query<(), Or<(Added<MapPiece>, Added<KeepsSize>, Added<KeepsWidth>)>>,
    mut pieces: Query<&mut Visibility, (With<MapPiece>, Without<OverviewPiece>)>,
    mut overview: Query<&mut Visibility, (With<OverviewPiece>, Without<MapPiece>)>,
    mut marks: Query<&mut Transform, (With<KeepsSize>, Without<KeepsWidth>)>,
    mut lines: Query<&mut Transform, (With<KeepsWidth>, Without<KeepsSize>)>,
) {
    if !zoom.is_changed() && added.is_empty() {
        return;
    }
    let scale = zoom.scale();
    let (full, shrunk) = match *zoom {
        MapZoom::Map => (Visibility::Visible, Visibility::Hidden),
        MapZoom::Overview => (Visibility::Hidden, Visibility::Visible),
    };
    for mut visibility in &mut pieces {
        visibility.set_if_neq(full);
    }
    for mut visibility in &mut overview {
        visibility.set_if_neq(shrunk);
    }
    for mut transform in &mut marks {
        let wanted = Vec3::new(scale, scale, 1.0);
        if transform.scale != wanted {
            transform.scale = wanted;
        }
    }
    for mut transform in &mut lines {
        let wanted = Vec3::new(1.0, scale, 1.0);
        if transform.scale != wanted {
            transform.scale = wanted;
        }
    }
}

/// Keeps the party's marker where the party is.
fn follow_party(
    game: Res<GameWorld>,
    queue: Option<Res<PlaybackQueue>>,
    spots: Res<PlaceSpots>,
    mut markers: Query<&mut Transform, With<PartyMarker>>,
) {
    // Where playback shows the party, which may be behind the world.
    let at = match queue {
        Some(queue) => spot_point(queue.0.shown.spot, &spots),
        None => party_point(&game.0, &spots),
    };
    for mut transform in &mut markers {
        if transform.translation.truncate() != at {
            transform.translation = at.extend(transform.translation.z);
        }
    }
}

/// Colours the selected place's dot.
fn colour_dots(
    selected: Res<SelectedPlace>,
    added: Query<(), Added<PlaceDot>>,
    mut dots: Query<(&PlaceDot, &mut Sprite)>,
) {
    if !selected.is_changed() && added.is_empty() {
        return;
    }
    for (dot, mut sprite) in &mut dots {
        let colour = if selected.0 == Some(dot.0) {
            SELECTED_COLOUR
        } else {
            DOT_COLOUR
        };
        if sprite.color != colour {
            sprite.color = colour;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::first_leg;
    use crate::game::{GamePlugin, InsertWorld};
    use crate::render::camera::PixelCanvasPlugin;
    use bevy::camera::ScalingMode;
    use bevy::window::WindowResolution;
    use varif_core::{Command, GameMinutes};

    /// A headless app on the title screen, with a window of `width` ×
    /// `height` physical pixels.
    fn map_app(width: u32, height: u32) -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            GamePlugin,
            PixelCanvasPlugin,
            StrategicViewPlugin,
        ))
        .init_asset::<Image>()
        .insert_world(first_leg());
        app.world_mut().spawn((
            Window {
                resolution: WindowResolution::new(width, height),
                ..default()
            },
            PrimaryWindow,
        ));
        app.update();
        app
    }

    /// Leaves the title screen, as a tap on it does.
    fn leave_title(app: &mut App) {
        app.world_mut()
            .resource_mut::<NextState<Mode>>()
            .set(Mode::Strategic);
        app.update();
        app.update();
    }

    fn count<C: Component>(app: &mut App) -> usize {
        let world = app.world_mut();
        world.query_filtered::<(), With<C>>().iter(world).count()
    }

    fn visible<C: Component>(app: &mut App) -> Vec<bool> {
        let world = app.world_mut();
        world
            .query_filtered::<&Visibility, With<C>>()
            .iter(world)
            .map(|visibility| *visibility != Visibility::Hidden)
            .collect()
    }

    fn camera(app: &mut App) -> (Vec2, f32) {
        let world = app.world_mut();
        let (transform, projection) = world
            .query_filtered::<(&Transform, &Projection), With<WorldCamera>>()
            .single(world)
            .unwrap();
        let Projection::Orthographic(ortho) = projection else {
            panic!("the world camera is orthographic");
        };
        (transform.translation.truncate(), ortho.scale)
    }

    /// The layout file with one place moved, as the editor saves it.
    fn moved(key: &str, to: (i32, i32)) -> MapLayout {
        let mut entries = MapLayout::from_text(MAP_LAYOUT).unwrap().entries().clone();
        entries.insert(key.to_string(), to);
        MapLayout::new(entries)
    }

    fn dot_point(app: &mut App, place: PlaceId) -> Vec2 {
        let world = app.world_mut();
        world
            .query::<(&PlaceDot, &Transform)>()
            .iter(world)
            .find(|(dot, _)| dot.0 == place)
            .map(|(_, transform)| transform.translation.truncate())
            .unwrap()
    }

    #[test]
    fn a_new_layout_moves_the_dots_and_leaves_the_view_alone() {
        let mut app = map_app(1920, 1080);
        leave_title(&mut app);
        let view = *app.world().resource::<MapView>();
        let falls = first_leg().find_place("falls").unwrap();
        let dots = count::<PlaceDot>(&mut app);

        app.world_mut().resource_mut::<GameLayout>().0 = moved("falls", (1000, 1000));
        app.update();

        let there = map_to_world(Vec2::new(1000.0, 1000.0));
        assert_eq!(app.world().resource::<PlaceSpots>().of(falls), there);
        assert_eq!(dot_point(&mut app, falls), there);
        assert_eq!(count::<PlaceDot>(&mut app), dots);
        assert_eq!(*app.world().resource::<MapView>(), view);
    }

    /// Done when (roadmap step 22): a layout the editor saves moves the dot
    /// in a running game, with no restart.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_layout_file_saved_while_the_game_runs_moves_the_dot() {
        let dir = std::env::temp_dir().join(format!("varif-layout-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("map_layout.ron");
        std::fs::write(&file, MAP_LAYOUT).unwrap();

        let mut app = map_app(1920, 1080);
        app.insert_resource(LayoutFile::new(file.clone()));
        leave_title(&mut app);
        let falls = first_leg().find_place("falls").unwrap();
        let before = dot_point(&mut app, falls);

        // The editor saves the file with the falls moved.
        let entries = moved("falls", (1000, 1000)).entries().clone();
        let text = varif_core::layout::layout_file_text(MAP_LAYOUT, &entries);
        std::fs::write(&file, text).unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(later)
            .unwrap();
        app.update();
        app.update();
        std::fs::remove_dir_all(&dir).unwrap();

        let after = dot_point(&mut app, falls);
        assert_ne!(after, before);
        assert_eq!(after, map_to_world(Vec2::new(1000.0, 1000.0)));
    }

    #[test]
    fn the_title_screen_shows_no_map() {
        let mut app = map_app(1920, 1080);
        assert_eq!(count::<MapPiece>(&mut app), 0);
        assert_eq!(count::<PlaceDot>(&mut app), 0);
    }

    #[test]
    fn leaving_the_title_lays_out_the_map_around_the_party() {
        let mut app = map_app(1920, 1080);
        leave_title(&mut app);
        let world = first_leg();

        assert_eq!(count::<MapPiece>(&mut app), 9);
        assert_eq!(count::<OverviewPiece>(&mut app), 1);
        assert_eq!(count::<PlaceDot>(&mut app), world.places.len());
        assert_eq!(count::<RoadLine>(&mut app), world.roads.len());
        assert_eq!(count::<PartyMarker>(&mut app), 1);

        // The party starts in Sthepenhall, at (1117, 1303) on the map.
        assert_eq!(camera(&mut app), (Vec2::new(1117.0, -1303.0), 1.0));
        assert_eq!(
            *app.world().resource::<CanvasSize>(),
            CanvasSize(TIER_4_CANVAS)
        );
    }

    #[test]
    fn a_phone_held_upright_gets_an_upright_canvas() {
        let mut app = map_app(1080, 2340);
        leave_title(&mut app);
        assert_eq!(app.world().resource::<CanvasSize>().0, UVec2::new(360, 640));
        // The picture shows 360 × 640 world units, the canvas's own shape.
        // A 480 × 270 projection left over from startup is what stretched
        // the map on a phone.
        let world = app.world_mut();
        let projection = world
            .query_filtered::<&Projection, With<WorldCamera>>()
            .single(world)
            .unwrap();
        let Projection::Orthographic(ortho) = projection else {
            panic!("the world camera is orthographic");
        };
        let ScalingMode::Fixed { width, height } = ortho.scaling_mode else {
            panic!("the world camera is fixed to the canvas");
        };
        assert_eq!((width, height), (360.0, 640.0));
        assert_eq!(ortho.area.width(), 360.0);
        assert_eq!(ortho.area.height(), 640.0);
    }

    #[test]
    fn the_overview_swaps_the_pieces_and_keeps_marks_their_size() {
        let mut app = map_app(1920, 1080);
        leave_title(&mut app);
        assert!(visible::<MapPiece>(&mut app).iter().all(|shown| *shown));
        assert_eq!(visible::<OverviewPiece>(&mut app), vec![false]);

        *app.world_mut().resource_mut::<MapZoom>() = MapZoom::Overview;
        app.update();
        assert!(visible::<MapPiece>(&mut app).iter().all(|shown| !*shown));
        assert_eq!(visible::<OverviewPiece>(&mut app), vec![true]);
        assert_eq!(camera(&mut app).1, 3.0);

        let world = app.world_mut();
        let dots: Vec<Vec3> = world
            .query_filtered::<&Transform, With<PlaceDot>>()
            .iter(world)
            .map(|transform| transform.scale)
            .collect();
        assert!(dots.iter().all(|scale| *scale == Vec3::new(3.0, 3.0, 1.0)));
        let lines: Vec<Vec3> = world
            .query_filtered::<&Transform, With<RoadLine>>()
            .iter(world)
            .map(|transform| transform.scale)
            .collect();
        assert!(lines.iter().all(|scale| *scale == Vec3::new(1.0, 3.0, 1.0)));
    }

    #[test]
    fn the_camera_sits_on_whole_canvas_pixels() {
        let mut app = map_app(1920, 1080);
        leave_title(&mut app);
        app.world_mut().resource_mut::<MapView>().centre = Vec2::new(1000.4, -800.6);
        app.update();
        assert_eq!(camera(&mut app).0, Vec2::new(1000.0, -801.0));

        *app.world_mut().resource_mut::<MapZoom>() = MapZoom::Overview;
        app.update();
        // Whole canvas pixels are three world units apart at the overview.
        assert_eq!(camera(&mut app).0, Vec2::new(999.0, -801.0));
    }

    #[test]
    fn on_the_road_the_marker_is_the_fraction_walked_along_the_line() {
        let mut world = first_leg();
        let spots = PlaceSpots(
            GameLayout::default()
                .0
                .positions(&world)
                .into_iter()
                .map(|(x, y)| map_to_world(Vec2::new(x, y)))
                .collect(),
        );
        let start = world.party_at;
        assert_eq!(party_point(&world, &spots), spots.of(start));

        // The neighbour with the longest road, so that an hour on it ends
        // partway along.
        let (next, _) = world
            .neighbours(start)
            .into_iter()
            .max_by_key(|(_, road)| road.length)
            .unwrap();
        world
            .apply(Command::Travel {
                to: next,
                time: GameMinutes::from_hours(1),
            })
            .unwrap();
        let journey = world.journey.unwrap();
        let fraction = (journey.walked.leagues() / journey.length.leagues()) as f32;
        let expected = spots.of(journey.from).lerp(spots.of(journey.to), fraction);
        assert!((party_point(&world, &spots) - expected).length() < 1e-3);
        assert!(fraction > 0.0 && fraction < 1.0);
    }

    /// The logical window position of a world point, on a 1920 × 1080
    /// window: the canvas is 640 × 360 at three screen pixels each, with
    /// no bars.
    fn window_at(app: &mut App, world_point: Vec2) -> Vec2 {
        let (camera, scale) = camera(app);
        let canvas = Vec2::new(320.0, 180.0)
            + Vec2::new(world_point.x - camera.x, camera.y - world_point.y) / scale;
        canvas * 3.0
    }

    fn gesture(app: &mut App, gesture: PointerGesture) {
        app.world_mut().write_message(gesture);
        app.update();
    }

    fn selected(app: &App) -> Option<PlaceId> {
        app.world().resource::<SelectedPlace>().0
    }

    fn spot_of(app: &App, key: &str) -> Vec2 {
        let place = app
            .world()
            .resource::<GameWorld>()
            .0
            .find_place(key)
            .unwrap();
        app.world().resource::<PlaceSpots>().of(place)
    }

    #[test]
    fn a_tap_on_a_dot_selects_its_place_and_a_tap_elsewhere_clears_it() {
        let mut app = map_app(1920, 1080);
        leave_title(&mut app);
        let yhlgrym = app.world().resource::<GameWorld>().0.find_place("yhlgrym");

        // A finger's width off the dot still hits it.
        let spot = spot_of(&app, "yhlgrym");
        let at = window_at(&mut app, spot) + Vec2::new(12.0, -9.0);
        gesture(&mut app, PointerGesture::Tap { at });
        assert_eq!(selected(&app), yhlgrym);
        assert!(hud(&mut app).contains("Yhlgrym"));

        gesture(
            &mut app,
            PointerGesture::Tap {
                at: Vec2::new(5.0, 5.0),
            },
        );
        assert_eq!(selected(&app), None);
    }

    #[test]
    fn a_drag_pans_the_map_with_the_finger() {
        let mut app = map_app(1920, 1080);
        leave_title(&mut app);
        let before = app.world().resource::<MapView>().centre;
        // 30 logical pixels right and 15 down is 10 and 5 canvas pixels: the
        // map follows the finger, so the view moves the other way.
        gesture(
            &mut app,
            PointerGesture::Drag {
                by: Vec2::new(30.0, 15.0),
            },
        );
        assert_eq!(
            app.world().resource::<MapView>().centre,
            before + Vec2::new(-10.0, 5.0)
        );
    }

    #[test]
    fn zooming_out_keeps_the_point_under_the_pointer_and_back_again() {
        let mut app = map_app(1920, 1080);
        leave_title(&mut app);
        let yhlgrym = spot_of(&app, "yhlgrym");
        let at = window_at(&mut app, yhlgrym) + Vec2::new(1.5, 1.5);

        gesture(&mut app, PointerGesture::Zoom { closer: false, at });
        assert_eq!(*app.world().resource::<MapZoom>(), MapZoom::Overview);
        app.update();
        let still = window_at(&mut app, yhlgrym);
        assert!(still.distance(at) < 9.0, "{still} is not near {at}");

        gesture(&mut app, PointerGesture::Zoom { closer: true, at });
        assert_eq!(*app.world().resource::<MapZoom>(), MapZoom::Map);
    }

    fn hud(app: &mut App) -> String {
        let world = app.world_mut();
        world
            .query_filtered::<&Text, With<Hud>>()
            .single(world)
            .unwrap()
            .0
            .clone()
    }

    #[test]
    fn the_hud_says_where_the_party_is_and_what_is_selected() {
        let world = first_leg();
        let shown = Shown::of(&world);
        let text = hud_text(&world, &shown, None, None, false);
        assert!(text.starts_with("At Sthepenhall"), "{text}");
        assert!(text.ends_with(HUD_HINT), "{text}");
        assert!(!text.contains("Selected"));
        // The second line is the date and the time.
        let moment = shown.moment;
        let when = format!("{}, {:02}:{:02}", moment.date, moment.hour, moment.minute);
        assert_eq!(text.lines().nth(1), Some(when.as_str()));

        let yhlgrym = world.find_place("yhlgrym").unwrap();
        let text = hud_text(&world, &shown, Some(yhlgrym), Some("Refused: no."), false);
        assert!(text.contains("Selected: Yhlgrym"), "{text}");
        assert!(text.contains("Refused: no."), "{text}");

        // In the town, the site the party stands at, and how to walk.
        let mut town = world.clone();
        town.apply(Command::MoveTo { cell: (8, 4) }).unwrap();
        let place = town.place(town.party_at).unwrap();
        let market = place.site(town.party_site.unwrap()).unwrap().name.clone();
        let text = hud_text(&town, &Shown::of(&town), None, None, true);
        assert!(
            text.starts_with(&format!("At Sthepenhall, {market}")),
            "{text}"
        );
        assert!(text.ends_with(TOWN_HINT), "{text}");

        let mut world = world;
        let (next, _) = world.neighbours(world.party_at).into_iter().next().unwrap();
        let name = world.place(next).unwrap().name.clone();
        world
            .apply(Command::Travel {
                to: next,
                time: GameMinutes::from_hours(1),
            })
            .unwrap();
        if world.journey.is_some() {
            let text = hud_text(&world, &Shown::of(&world), None, None, false);
            assert!(
                text.starts_with(&format!("On the road from Sthepenhall to {name}")),
                "{text}"
            );
        }
    }

    #[test]
    fn gestures_are_ignored_while_an_encounter_card_is_open() {
        let mut app = map_app(1920, 1080);
        let playback = crate::game::playback::Playback::new(&app.world().resource::<GameWorld>().0);
        app.insert_resource(PlaybackQueue(playback));
        leave_title(&mut app);
        let at = app.world().resource::<GameWorld>().0.party_at;
        app.world_mut()
            .resource_mut::<PlaybackQueue>()
            .0
            .push([crate::game::playback::Beat::Encounter { from: at, to: at }]);
        let before = app.world().resource::<MapView>().centre;
        app.world_mut().write_message(PointerGesture::Drag {
            by: Vec2::new(60.0, 0.0),
        });
        app.update();
        assert_eq!(app.world().resource::<MapView>().centre, before);
    }

    #[test]
    fn loading_a_new_world_rebuilds_marks_and_party_marker() {
        let mut app = map_app(1920, 1080);
        leave_title(&mut app);
        let mut other = first_leg();
        let yhlgrym = other.find_place("yhlgrym").unwrap();
        other.party_at = yhlgrym;
        other.party_site = None;
        other.party_pos = None;
        app.world_mut()
            .write_message(crate::game::LoadWorld(Box::new(other)));
        app.update();
        app.update();
        let expected = app.world().resource::<PlaceSpots>().of(yhlgrym);
        let world = app.world_mut();
        let marker = world
            .query_filtered::<&Transform, With<PartyMarker>>()
            .single(world)
            .unwrap()
            .translation
            .truncate();
        assert_eq!(marker, expected);
    }

    #[test]
    fn leaving_the_title_shows_the_hud() {
        let mut app = map_app(1920, 1080);
        leave_title(&mut app);
        assert!(hud(&mut app).starts_with("At Sthepenhall"));
    }
}
