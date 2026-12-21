//! From world ids to the entities that show them.
//!
//! An entity that shows a place, a site or a person carries a
//! [`PlaceRef`], [`SiteRef`] or [`PersonRef`], so a click on it can be
//! turned back into a command. The indexes go the other way. They are
//! rebuilt when the world is replaced or a ref is added, changed or
//! removed. When two entities claim the same id, the lowest entity wins,
//! so the result does not depend on query order.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use std::collections::BTreeMap;
use varif_core::{PersonId, PlaceId, SiteId};

use super::world_res::WorldGeneration;

/// The entity shows this place.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaceRef(pub PlaceId);

/// The entity shows this site of this place.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SiteRef(pub PlaceId, pub SiteId);

/// The entity shows this person.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PersonRef(pub PersonId);

/// The entity showing each place, by place id.
#[derive(Resource, Default, Debug)]
pub struct PlaceIndex(Vec<Option<Entity>>);

/// The entity showing each site, by place and site.
#[derive(Resource, Default, Debug)]
pub struct SiteIndex(BTreeMap<(PlaceId, SiteId), Entity>);

/// The entity showing each person, by person id.
#[derive(Resource, Default, Debug)]
pub struct PersonIndex(Vec<Option<Entity>>);

impl PlaceIndex {
    pub fn get(&self, id: PlaceId) -> Option<Entity> {
        self.0.get(id.index()).copied().flatten()
    }
}

impl SiteIndex {
    pub fn get(&self, place: PlaceId, site: SiteId) -> Option<Entity> {
        self.0.get(&(place, site)).copied()
    }
}

impl PersonIndex {
    pub fn get(&self, id: PersonId) -> Option<Entity> {
        self.0.get(id.index()).copied().flatten()
    }
}

/// Puts `entity` at `index`, keeping the lower entity if one is there.
fn place_in(slots: &mut Vec<Option<Entity>>, index: usize, entity: Entity) {
    if slots.len() <= index {
        slots.resize(index + 1, None);
    }
    let slot = &mut slots[index];
    *slot = Some(slot.map_or(entity, |held| held.min(entity)));
}

/// Any place, site or person reference added or changed this frame.
type AnyRefChanged = Or<(Changed<PlaceRef>, Changed<SiteRef>, Changed<PersonRef>)>;

/// The entities the indexes are built from, and whether any changed.
#[derive(SystemParam)]
pub struct RefEntities<'w, 's> {
    places: Query<'w, 's, (Entity, &'static PlaceRef)>,
    sites: Query<'w, 's, (Entity, &'static SiteRef)>,
    people: Query<'w, 's, (Entity, &'static PersonRef)>,
    changed: Query<'w, 's, (), AnyRefChanged>,
}

/// The references removed since last frame.
#[derive(SystemParam)]
pub struct GoneRefs<'w, 's> {
    places: RemovedComponents<'w, 's, PlaceRef>,
    sites: RemovedComponents<'w, 's, SiteRef>,
    people: RemovedComponents<'w, 's, PersonRef>,
}

/// The three indexes.
#[derive(SystemParam)]
pub struct Indexes<'w> {
    places: ResMut<'w, PlaceIndex>,
    sites: ResMut<'w, SiteIndex>,
    people: ResMut<'w, PersonIndex>,
}

/// Rebuilds the three indexes when anything they read has changed.
pub fn rebuild_indexes(
    generation: Res<WorldGeneration>,
    refs: RefEntities,
    gone: GoneRefs,
    indexes: Indexes,
) {
    let RefEntities {
        places,
        sites,
        people,
        changed,
    } = refs;
    let GoneRefs {
        places: mut gone_places,
        sites: mut gone_sites,
        people: mut gone_people,
    } = gone;
    let Indexes {
        places: mut place_index,
        sites: mut site_index,
        people: mut person_index,
    } = indexes;
    // Read every removal list, so none is left over for the next frame.
    let removed =
        gone_places.read().count() + gone_sites.read().count() + gone_people.read().count();
    if !generation.is_changed() && changed.is_empty() && removed == 0 {
        return;
    }
    place_index.0.clear();
    for (entity, PlaceRef(id)) in &places {
        place_in(&mut place_index.0, id.index(), entity);
    }
    site_index.0.clear();
    for (entity, SiteRef(place, site)) in &sites {
        site_index
            .0
            .entry((*place, *site))
            .and_modify(|held| *held = (*held).min(entity))
            .or_insert(entity);
    }
    person_index.0.clear();
    for (entity, PersonRef(id)) in &people {
        place_in(&mut person_index.0, id.index(), entity);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::test_app;

    #[test]
    fn a_spawned_ref_is_found_and_a_despawned_one_is_not() {
        let mut app = test_app();
        let keep = app.world_mut().spawn(PlaceRef(PlaceId(2))).id();
        let site = app.world_mut().spawn(SiteRef(PlaceId(2), SiteId(1))).id();
        let person = app.world_mut().spawn(PersonRef(PersonId(5))).id();
        app.update();

        assert_eq!(
            app.world().resource::<PlaceIndex>().get(PlaceId(2)),
            Some(keep)
        );
        assert_eq!(app.world().resource::<PlaceIndex>().get(PlaceId(0)), None);
        assert_eq!(
            app.world()
                .resource::<SiteIndex>()
                .get(PlaceId(2), SiteId(1)),
            Some(site)
        );
        assert_eq!(
            app.world().resource::<PersonIndex>().get(PersonId(5)),
            Some(person)
        );

        app.world_mut().despawn(person);
        app.update();
        assert_eq!(app.world().resource::<PersonIndex>().get(PersonId(5)), None);
        assert_eq!(
            app.world().resource::<PlaceIndex>().get(PlaceId(2)),
            Some(keep)
        );
    }

    #[test]
    fn two_claims_on_one_place_go_to_the_lower_entity() {
        let mut app = test_app();
        let first = app.world_mut().spawn(PlaceRef(PlaceId(1))).id();
        let second = app.world_mut().spawn(PlaceRef(PlaceId(1))).id();
        app.update();
        assert_eq!(
            app.world().resource::<PlaceIndex>().get(PlaceId(1)),
            Some(first.min(second))
        );
    }

    #[test]
    fn a_changed_ref_moves_in_the_index() {
        let mut app = test_app();
        let entity = app.world_mut().spawn(PlaceRef(PlaceId(1))).id();
        app.update();
        app.world_mut()
            .entity_mut(entity)
            .insert(PlaceRef(PlaceId(3)));
        app.update();
        let index = app.world().resource::<PlaceIndex>();
        assert_eq!(
            (index.get(PlaceId(1)), index.get(PlaceId(3))),
            (None, Some(entity))
        );
    }
}
