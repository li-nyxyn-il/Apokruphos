//! Authoring generators for Varif: tools that write world data for review,
//! outside the game. The first is the NPC generator ([`npc`]).
//!
//! Nothing here runs in the game loop, and nothing here touches
//! `World.rng`: a generator keeps its own [`varif_core::rng::Rng`], seeded
//! from its parameters, so making a batch can never change a save's
//! history (NPC Generation Pipeline design, 4.1 and Phase D).

pub mod npc;
