//! The world model of Varif.
//!
//! This crate holds the whole state of the Neck in one [`World`] value. Nothing
//! here knows about rendering, input or any game engine. A front end (the
//! Bevy game `varif-bevy` or the command-line rules tester `varif-cli`) does
//! three things:
//!
//! 1. loads a world from a data file with [`load_world`],
//! 2. sends it [`Command`]s through [`World::apply`],
//! 3. shows the player the [`Event`]s that come back.

pub mod across;
pub mod apokrupha;
pub mod arms;
pub mod audio;
pub mod authoring;
pub mod bands;
pub mod bubble;
#[cfg(feature = "bundled")]
pub mod bundled;
pub mod burial;
pub mod calendar;
pub mod camp_ground;
pub mod camp_seats;
pub mod captives;
pub mod captivity;
pub mod caravan;
pub mod cares;
pub mod character;
pub mod checks;
pub mod chunk;
pub mod combat;
pub mod command;
pub mod company;
pub mod constellations;
pub mod crime;
pub mod crossing;
pub mod data;
pub mod deeds;
pub mod dialogue;
#[cfg(not(target_arch = "wasm32"))]
pub mod drainage;
pub mod edits;
pub mod encounter;
pub mod ending;
pub mod errands;
pub mod evening;
pub mod faction;
pub mod fatigue;
pub mod favor;
pub mod gather;
pub mod greenery;
pub mod herds;
pub mod idle;
pub mod ids;
pub mod interpret;
pub mod journal;
pub mod knowledge;
pub mod landforms;
pub mod law;
pub mod layout;
pub mod leaguestones;
pub mod library;
pub mod lighting;
pub mod maps;
pub mod marks;
pub mod materials;
pub mod migration;
pub mod mob;
pub mod models;
pub mod moon;
pub mod mourning;
pub mod mythos;
pub mod nav;
pub mod npc;
pub mod offroad;
pub mod packed_heights;
pub mod provisions;
pub mod pump;
pub mod pylgrym;
pub mod quest;
pub mod quest_data;
pub mod ranges;
pub mod region;
pub mod replay;
pub mod rites;
pub mod rng;
pub mod road_path;
pub mod road_raster;
pub mod road_shape;
pub mod roam;
pub mod robbers;
pub mod sandbox;
pub mod save;
pub mod scatter;
pub mod schedule;
pub mod sculpt;
pub mod skills;
pub mod sky;
pub mod slaver;
pub mod space;
pub mod stable;
pub mod stamp;
pub mod standing_camp;
pub mod staying;
pub mod streams;
pub mod sun;
pub mod talks;
pub mod taming;
pub mod terrain_textures;
pub mod text;
pub mod tongues;
pub mod town;
pub mod town_fill;
pub mod trade;
pub mod trail;
pub mod transitions;
pub mod trip;
pub mod units;
pub mod vengeance;
pub mod water;
pub mod way;
pub mod weather;
pub mod world;
pub mod world_dir;

pub use across::{travel_across, way_across, CrossWay, Crossed};
pub use apokrupha::{ProfaneRite, RiteNeeds, Teaching, RITE_HOURS};
pub use arms::{Arms, ARMS_FILE};
pub use audio::{
    audio_asset_problems, audio_situation_problems, audio_world_problems, parse_audio, AmbientPool,
    AmbientTrack, ArrivalCue, AudioBus, AudioConfig, AudioError, AudioTrack, AUDIO_FILE,
    AUDIO_FORMAT, DEDICATED_SITUATIONS, DEFAULT_IN_REGION_WEIGHT, DEFAULT_IN_SITUATION_WEIGHT,
    DEFAULT_OUT_OF_REGION_WEIGHT, DOMAIN_MUSIC, MAX_GAIN, MUSIC_SITUATIONS,
};
pub use authoring::{AuthoringDoc, EditError, EditOp, History, ListOp};
pub use bands::{BandNews, Hiring, BAND_WAITS_DAYS, LOOKING_FOR_WORK, TAKES_A_CAPTAIN};
pub use bubble::{
    spot_cell, Bubble, BubbleError, RoadSpot, RoadTrack, WorldGen, BUBBLE_SIDE, TRACK_WINDOW,
};
pub use burial::{Body, DeadDeed, Mark, Rest, Tend};
pub use calendar::{
    Date, DAYS_PER_WEEK, DAYS_PER_YEAR, HOURS_PER_DAY, MINUTES_PER_DAY, MINUTES_PER_HOUR,
};
pub use camp_ground::{
    good_ground_before_dark, lay_camp, plan_camp, plan_camp_toward, CampFire, CampLayout,
    CampNeeds, CampTrouble, NoRoom, Pair, RoomAt, PITCH_REACH,
};
pub use camp_seats::{CampSeat, CAMP_GROUNDS, SITS_APART};
pub use captives::{Captive, CaptiveDeal, CaptiveEnd};
pub use captivity::{
    CaptiveChoice, CaptiveOption, CaptivePage, Captivity, CaptorKind, Debt, Freedom, Lender,
    RansomOffer,
};
pub use caravan::{
    fare, CaravanLine, CaravanOffer, Ride, RideOver, CARAVAN_DAYS, CARAVAN_WAITS_MINUTES,
    FARE_LOAD, LEAGUES_PER_COPPER,
};
pub use cares::{Act, Care};
pub use character::{
    Akstada, Blood, Character, Effect, EffectKind, EffectPayload, EquipSlot, Equipped, Heritage,
    Item, ItemType, NewCharacter, Rarity, Role, Sex, SheetError, Tongue, BASE_ATTITUDE,
    BASE_FATIGUE, BASE_HEALTH, BASE_LEVEL, BASE_RESILIENCE, MAX_AGE, MAX_ATTITUDE, MIN_AGE,
    MIN_ATTITUDE, SUPPLY_DURABILITY, SUPPLY_VALUE, SUPPLY_WEIGHT,
};
pub use checks::{
    map_layout_warnings, parse_map_layout, road_shape_warnings, world_warnings, DataWarning,
};
pub use chunk::{
    biome_of, cell_walkable, cells_join, generate_chunk, generate_chunk_with_roads, ground_height,
    ground_height_coarse, ground_joins, is_ford, is_water, overlay_of, Chunk, BRIDGE, CLIFF, RAMP, ROAD,
    STAIRS, STAMP, SUB_STEPS, WATER,
};
pub use command::{
    game_minutes, game_seconds, real_ms_until_next_game_minute, real_ms_until_next_minute_from,
    AdvanceKind, ClockAdvance, Command, CommandError, DebugCommand, Event, MemberFatigue,
    MemberResilience, Packed, PlayerSetup, Stat, MAKE_CAMP_HOURS, MAX_TIME_SCALE, MIN_TIME_SCALE,
    NOT_BY_YOU, PACK_UP_HOURS, REST_HOURS, SECONDS_PER_MINUTE,
};
pub use company::{Company, GO_WITH, INN_BEDS};
pub use constellations::{
    parse_constellations, Constellations, ConstellationsError, Figure, FigureStar, Tier,
    CONSTELLATIONS_FILE, CONSTELLATIONS_FORMAT,
};
pub use crime::{CrimeId, CrimeRecord, CrimeReport, CrimeStatus};
pub use crossing::{Crossing, CrossingChange, CrossingData, CrossingKind, CrossingState};
pub use data::{
    check_factions_file, check_person_file, check_topics, check_tree, check_world_file,
    factions_file_text, load_world, load_world_with, load_world_with_people,
    load_world_with_quests, parse_factions_file, parse_world_file, person_file_of,
    person_file_text, read_factions_file, read_people_dir, unreachable_nodes, world_file_text,
    DataError, FactionEntry, FactionsFile, PersonFile, RoadData, ScheduleData, SpanData, StartData,
    TreeProblem, WorldFile,
};
pub use deeds::{deeds_to_reach, step_cost, Deed, DeedDone, FoeKind, MAX_LEVEL};
pub use dialogue::{
    default_tree, Action, Choice, Compare, Condition, DialogueTree, Entry, Frame, Node, Sprite,
    Topic, TopicPlace, DEFAULT_START,
};
#[cfg(not(target_arch = "wasm32"))]
pub use drainage::{survey_base, survey_water, Found};
pub use edits::{
    edits_file_stem, height_base, BiomeEdit, ChunkEdits, EditsError, HeightEdit, TerrainEdits,
    EDITS_DIR, EDITS_FORMAT,
};
pub use ending::{ClosingPage, Fallen, Slayer};
pub use errands::{Errand, ErrandLeg, ErrandPlan, Finding, Task};
pub use evening::{Job, RoadAhead};
pub use faction::{
    default_crime_kinds, legacy_factions, CrimeKind, Faction, FactionId, FactionKind, FactionRole,
    Hostility, RoleId, Share, BASE_ROLE_WEIGHT, DEFAULT_CHILD_SHARE, DEFAULT_PARENT_SHARE,
    MAX_HOSTILITY, MIN_HOSTILITY,
};
pub use fatigue::{
    Activity, CAMP_RECOVERY_PER_MINUTE, FATIGUE_UNITS_PER_POINT, INN_RECOVERY_PER_MINUTE,
};
pub use favor::{beyond_book, standing_name, Beyond, Favor, CHOSEN, DOUBT, FAVOURED, FORSAKEN};
pub use gather::{gather_book, Find, GatherBook, Gathered, Supply, GATHER_FILE, GATHER_REACH};
pub use greenery::{
    parse_greenery, Grass, Greenery, GreeneryError, GREENERY_FILE, GREENERY_FORMAT, MOST_BLADES,
    TALLEST_BLADE_CM,
};
pub use herds::{herds_near, Herd, HERD_SQUARE};
pub use idle::{
    idle_pool, Idle, IdlePool, IdleWhen, Stood, BOUT_SECONDS, IDLES_FILE, MAX_IDLE_RADIUS,
    SAUNTER_CELLS_PER_MINUTE,
};
pub use ids::{PersonId, PlaceId, SiteId};
pub use interpret::{Understanding, TALK_LEVEL};
pub use journal::{JournalLine, JournalObjective, JournalQuest};
pub use knowledge::{Explored, Knowledge, MapCell, PlayerKnowledge, RevealSource, MAX_AREA_SIDE};
pub use landforms::Landforms;
pub use law::{LawChoice, Sentence, Stop, StopStage};
pub use leaguestones::{leaguestone_book, LeaguestoneBook, StandingStone, LEAGUESTONES_FILE};
pub use library::{
    scholar_needs, text_book, Library, ScholarSteps, Text, TextBook, TextId, SCHOLAR_ATTITUDE,
    SCHOLAR_HOURS, TEXTS_FILE, TEXT_HOURS, TRANSLATION_TEACHES,
};
pub use lighting::{
    parse_lighting, KeyLight, LightingError, LightingFile, LightingKey, MoonFace, MoonLook,
    MoonMode, Rgb, StarLook, StarTone, TimeKey, DEFAULT_LIGHTING, LIGHTING_DIR, LIGHTING_FORMAT,
};
pub use maps::{
    Biome, BiomeMap, BiomeSidecar, BiomeTable, HeightMap, HeightSidecar, MapError, MapGrid,
    Overlay, OverlayMap, WaterKind, WorldMaps, HEIGHT_PNG, OVERLAY_PNG, STEP_METRES, STREAMS_FILE,
};
pub use marks::{new_mark_key, MapMark, MarkedSpot};
pub use materials::{
    parse_materials, Finish, Material, Materials, MaterialsError, SurfaceKind, MATERIALS_FILE,
    MATERIALS_FORMAT, MIN_ROUGHNESS,
};
pub use mob::{
    is_spirit, mob, mobs, Animal, Carcass, Condition as AnimalCondition, Family, MobDef, MobId,
    Offend, Patron, Protection, Spirit, Temperament, HORSE, OX,
};
pub use models::{
    parse_models, ModelEntry, ModelKind, Models, ModelsError, MODELS_DIR, MODELS_FILE,
};
pub use moon::{moon_at, Moon, MOON_CYCLE_DAYS};
pub use mourning::{mourning_words, MourningWords, MOURNING_FILE, SEAT_EMPTY_DAYS};
pub use mythos::{mythos_name, Mythos, Tale, Tone, MAX_TALE_SIZE};
pub use nav::{
    astar, mode_grid, Barrier, CrossingEdge, Entrances, Hierarchy, NavGrid, NavPath, BLOCKED,
    NAV_BLOCK,
};
pub use npc::{friendliness, Band, Bucket, DialogueLine, Standing, MIN_FRIENDLINESS_TO_TALK};
pub use offroad::{
    biome_terrain, step_quarters, step_terrain, travel_route, MacroField, MacroRoute,
    OFF_ROAD_ENCOUNTER_CHANCE, QUARTERS_PER_MINUTE,
};
pub use provisions::{
    map_item, rations_for, wagons_needed, Night, Portion, Stores, MAP_ITEM, PEOPLE_ON_FOOT,
    PEOPLE_PER_WAGON, STAR_CHART, TENT,
};
pub use pump::{apply_elapsed_frame, elapsed_game_seconds, is_running, until_next_minute};
pub use pylgrym::{mythos_words, PageAct, PageRow, PageSection};
pub use quest::{
    minutes_at, parse_quest_file, quest_file_text, NightDeed, Objective, Outcome, QuestDef,
    QuestDialogue, QuestKind, QuestRules, QuestState, Stage, Start, TopicRef, Transition, Trigger,
    Who, BACK, MAX_QUEST_ROUNDS,
};
pub use quest_data::{
    load_quests, people_quest_problems, quest_nodes, quest_problems, quest_warnings,
    read_quests_dir,
};
pub use region::{legacy_regions, Region, RegionId, DEFAULT_SUN_COLOUR};
pub use replay::{Replay, ReplayEntry, ReplayError};
pub use rng::{
    derive, mix, roll_chance, roll_range, Rng, DOMAIN_ENCOUNTER, DOMAIN_FIGHT, DOMAIN_GROUND,
};
pub use road_path::{
    crossed, downhill_way, easy_ground, lay_by_hand, line_distance, stretches, walkable_way,
    OnTheWay, RoadGround,
};
pub use road_raster::{
    gate_cell, gate_exit, road_end, water_crossings, RoadLine, RoadNet, GATE_EXIT,
};
pub use road_shape::{
    draft_on_terrain, shape_distance, shape_strays, trace_drawn_road, FoundShape, StrategicImage,
    SHAPE_LENGTH_SHARE, SLICE_ROADS,
};
pub use roam::{
    spawn_chunk, spawn_game, spawn_wraiths, MobContact, MobInstance, MobState, MobUid,
    CATCH_UP_MINUTES, CLEARED_DAYS, DESCENT, DOMAIN_ROAM, HUNT_SIGHT, MAX_ROAMING, NOTICE_DAY,
    NOTICE_NIGHT, ROAM_TICK, SPAWN_CLEARANCE, SPAWN_CLEARANCE_SMALL, WRAITH_CHANCE,
};
pub use robbers::{Holdup, RobberChoice};
pub use sandbox::{sandbox, speak_every_tongue, stand_before, SandboxSetup};
pub use save::{GameSave, GroundSave, SAVE_FORMAT};
pub use scatter::{
    generate_world_chunk, scatter_chunk, OverlayRules, Prop, ScatterPatch, ScatterRule,
    ScatterTable, SCATTER_TABLE,
};
pub use schedule::{RoadLeg, Schedule, Span, SpanProgress, Whereabouts};
pub use sculpt::{bake, clear, clear_preview, Brush, ClearMode, Dab, Leftover, Patch, Sculptor};
pub use skills::{rank_opens_at, Skill, SkillLock, MAX_RANK};
pub use sky::{
    Minor, Sky, MAJORS_PER_NIGHT, MINORS_PER_NIGHT, MINOR_CONSTELLATIONS, SKY_TURNS_AT_HOUR,
};
pub use space::{
    map_cell_centre, map_cell_origin, on_the_map, ChunkCoord, WorldCell, CELLS_PER_MAP_CELL,
    CHUNK_SIZE, MAP_HEIGHT, MAP_WIDTH,
};
pub use stable::{Missing, Spot, Wagon, PULLEY_LOAD, WAGON_OXEN, WAGON_STANDS_MINUTES};
pub use stamp::{
    generate_chunk_stamped, stamp_problems, towns_on_ground, Ground, Stamp, StampCell, StampProblem, Stamps, APRON,
    CHECK_SEEDS,
};
pub use standing_camp::{CampLeg, CampStores, Coming, Split, StandingCamp, Standpoint, CAMP_REACH};
pub use staying::{
    spirits_word, week_wages, Answer, Asking, Cause, Left, Reason, Service, Warning, MAX_SPIRITS,
};
pub use sun::{
    in_dawn_window, is_daylight, sun_at, sunrise, Sun, WorldTime, DAWN_WINDOW_MINUTES,
    DEFAULT_LATITUDE_MDEG, SUNRISE_ELEVATION_MDEG,
};
pub use talks::{talk_pool, Happening, Land, Manner, Setting, Talk, TalkPool, TALKS_DIR};
pub use terrain_textures::{
    parse_terrain_textures, TerrainTextures, TerrainTexturesError, TextureDefaults, TextureSpec,
    TERRAIN_TEXTURES_FILE, TERRAIN_TEXTURES_FORMAT, TERRAIN_TEXTURE_SIDE,
};
pub use tongues::{level_name, Learning, Lesson, Teacher, FLUENT, SCHOLAR};
pub use town::{
    row_heights, walk_minutes, write_height_row, Building, CellPos, CliffSide, StampMode, TownCell,
    TownGrid, TownWalk, INTERACTION_RANGE, MAX_TOWN_HEIGHT, SUBCELLS_PER_CELL,
    WALK_CELLS_PER_MINUTE, WALK_SUBCELLS_PER_MINUTE,
};
pub use town_fill::{
    fill_town, has_lots, town_seed, FillCell, TownFill, HOUSE_LOT, LOT, STREET_SPACING,
    STREET_WIDTH,
};
pub use trade::{
    asking_price, paying_price, regard_percent, trade_book, Good, Merchant, Offer, PackLine,
    PlacePrice, ShutWhy, StableGood, Stall, TradeBook, TradeView, Ware, DEAL_MINUTES, REFILL_DAYS,
    STALLS_OPEN, STALLS_SHUT, TRADE_FILE,
};
pub use trail::{Stretch, Trail};
pub use transitions::{
    parse_transitions, Reach, Transitions, WaterAppearance, WaterDepth, PTORMYK_LAKE,
    PTORMYK_VALLEY, TRANSITIONS_FILE,
};
pub use trip::NpcPosition;
pub use units::{
    on_foot, time_on_foot, Distance, GameMinutes, Terrain, TravelMode, HORSE_LOAD, PERSON_LOAD,
    WAGON_LOAD, WALK_MINUTES_PER_LEAGUE,
};
pub use water::{
    far_water, far_width, flood, lake_level, lay_river, water_changed, Bed, LakeData, RiverData,
    RiverPoint, Water, WaterData, MAX_RIVER_WIDTH,
};
pub use way::{back_to_the_road, quickest_way, travel_toward, Leg, Way};
pub use weather::{
    absolute_hour, weather_at, weather_since_epoch, Climate, Climates, Season, SeasonTable,
    SkyState, Visibility, Weather, WeatherError, WeatherRow, DEFAULT_CLIMATE, DOMAIN_WEATHER,
    EPOCH_HOURS, WEATHER_FILE,
};
pub use world::{
    BeforeJoining, DialogueOption, Homeward, Itinerary, JournalEntry, Journey, OffRoad, Person,
    Place, PlaceKind, Road, Route, Shunned, Site, SiteKind, Stay, Temple, TimeMode, World,
};
pub use world_dir::{
    read_world_dir, read_world_text, save_world_dir, world_part_texts, world_text_from_parts,
    EDITED_WORLD_FILES, WORLD_FILES,
};
