//! The NPC generator (NPC Generation Pipeline design, Phase D): batches of
//! people from a region, a place and other traits, written as people files
//! for review.
//!
//! - [`data`]: the data file `data/gen/npcs.ron`, which maps regions to
//!   heritages, Lines, name pools, roles and dialogue.
//! - [`params`]: what a batch is asked for.
//! - [`generate`]: making the batch, seeded and deterministic.
//! - [`registry`]: the names and keys people already have.
//! - [`output`]: writing it as `data/people`-style files.
//!
//! `varif gen-npcs` in varif-cli runs it.

pub mod data;
pub mod generate;
pub mod output;
pub mod params;
pub mod registry;

pub use data::{
    parse_npc_data, Address, DataProblem, Forms, Gate, LineDef, LineKind, LineTemplate, Marital,
    NameDef, NameSex, NpcData, RegionDef, RoleDef, Sex, Standing, Status, SuffixDef, NPC_DATA_FILE,
};
pub use generate::{generate, slug, Batch, GenError, Npc, NpcMeta, Report};
pub use output::{batch_text, header, npc_file_text, report_text, write_batch};
pub use params::{OnExhaust, Params, DEFAULT_SEED, MAX_COUNT};
pub use registry::Registry;

#[cfg(test)]
mod tests;
