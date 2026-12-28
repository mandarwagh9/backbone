//! What fits: every language model against the length of text it can work with.

use crate::{candidates, language_bytes};
use backbone_schemas::*;

/// Text lengths to show, in tokens. Each is twice the one before.
pub const LENGTHS: [u32; 6] = [8_192, 16_384, 32_768, 65_536, 131_072, 262_144];

#[derive(Debug, Clone)]
pub struct Column<'a> {
    pub model: &'a Model,
    pub variant: &'a Variant,
    /// Bytes for each of [`LENGTHS`]. `None` where it does not fit, or where the model cannot read
    /// that much.
    pub cells: [Option<u64>; LENGTHS.len()],
    /// The cell that the plan chose.
    pub picked: Option<usize>,
}

/// One column for each file of each model, smallest first, up to the first one after the largest
/// that fits. Only memory counts here: a model that fits can still be too slow.
pub fn what_fits<'a>(plan: &Plan, catalog: &'a Catalog) -> Vec<Column<'a>> {
    let pick = plan.pick(Ability::Text).filter(|p| p.fits);
    let mut all: Vec<Column> = candidates(catalog, Ability::Text)
        .map(|(model, variant)| {
            let Sizing::Language { max_context_tokens, .. } = model.sizing else {
                return Column { model, variant, cells: [None; LENGTHS.len()], picked: None };
            };
            let here = pick.filter(|p| p.model_id == model.id && p.variant_id == variant.id);
            Column {
                model,
                variant,
                cells: LENGTHS.map(|n| {
                    let bytes = language_bytes(model, variant, n);
                    (bytes <= plan.budget.bytes && n <= max_context_tokens).then_some(bytes)
                }),
                picked: here.and_then(|p| LENGTHS.iter().position(|n| Some(*n) == p.context_tokens)),
            }
        })
        .collect();
    all.sort_by_key(|c| (c.model.quality.rank, c.variant.total_bytes()));
    let last = all.iter().rposition(|c| c.cells[0].is_some());
    all.truncate(last.map_or(0, |i| i + 2));
    all
}
