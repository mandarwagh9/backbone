//! The list of models Backbone may recommend.

use crate::{Ability, Document};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Catalog {
    pub schema: String,
    /// ISO date of the last edit.
    pub updated: String,
    pub models: Vec<Model>,
}

impl Document for Catalog {
    const SCHEMA: &'static str = "backbone.catalog/1";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub publisher: String,
    /// A model that lists both `text` and `vision` covers two abilities with one download.
    pub abilities: Vec<Ability>,
    pub licence: Licence,
    pub engine: EngineKind,
    pub sizing: Sizing,
    pub quality: Quality,
    /// ISO date the entry was added.
    pub added: String,
    /// ISO date after which the entry should be looked at again.
    pub review_by: String,
    pub variants: Vec<Variant>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Licence {
    /// SPDX identifier, or the publisher's own name for it.
    pub id: String,
    pub commercial_use: CommercialUse,
    pub url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CommercialUse {
    Yes,
    No,
    Conditional,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub enum EngineKind {
    #[serde(rename = "llama.cpp")]
    LlamaCpp,
    #[serde(rename = "stable-diffusion.cpp")]
    StableDiffusionCpp,
}

/// Facts needed to work out how much memory a model takes beyond its files, and how to run it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Sizing {
    Language {
        max_context_tokens: u32,
        /// One token of 16-bit key-value cache, summed over the layers that keep one.
        kv_bytes_per_token: u64,
        /// Working buffers, on top of weights and cache.
        overhead_bytes: u64,
        /// Share of the weights read for each generated token. 1 for ordinary models, less for
        /// mixture-of-experts models, which use only a few experts at a time.
        active_fraction: f64,
    },
    Diffusion {
        width: u32,
        height: u32,
        steps: u32,
        /// Classifier-free guidance scale. Distilled models need 1.
        guidance: f64,
        /// Whether one image on a CPU is a matter of seconds or a few minutes at most.
        suits_cpu: bool,
        /// Working buffers at the size above.
        overhead_bytes: u64,
    },
}

/// Backbone's own ordering. Higher is preferred when several models fit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Quality {
    pub rank: u32,
    /// Where the rank comes from. Must say so when it is an editorial judgement.
    pub basis: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Variant {
    /// Unique within the model, for example `q4_k_m`.
    pub id: String,
    /// A model split into parts lists them in order, under the same role.
    pub files: Vec<ModelFile>,
    /// Date and machine of a successful load by a Backbone maintainer. `None` means that nobody
    /// has run it yet, and users are told so.
    #[serde(default)]
    pub load_tested: Option<String>,
}

impl Model {
    pub fn variant(&self, id: &str) -> Option<&Variant> {
        self.variants.iter().find(|v| v.id == id)
    }
}

impl Variant {
    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.bytes).sum()
    }

    pub fn file(&self, role: FileRole) -> Option<&ModelFile> {
        self.files.iter().find(|f| f.role == role)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ModelFile {
    pub role: FileRole,
    /// Hugging Face repository, `owner/name`.
    pub repo: String,
    /// Exact commit, so that a file cannot change under a recorded hash.
    pub revision: String,
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FileRole {
    /// Complete model, or the main part of a language model.
    Weights,
    /// Lets a language model read images.
    VisionProjector,
    /// Diffusion transformer or U-Net shipped apart from its other parts.
    DiffusionModel,
    TextEncoder,
    Vae,
}

impl Catalog {
    pub fn model(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.id == id)
    }

    /// Every problem found, in catalog order. An empty list means the catalog is usable.
    ///
    /// File paths end up on the user's disk, so this also blocks paths that could escape the
    /// model folder.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut model_ids = HashSet::new();
        for m in &self.models {
            let mut bad = |what: String| out.push(format!("{}: {what}", m.id));
            if !is_safe_name(&m.id) {
                bad("model id may only use letters, digits, '.', '_' and '-'".into());
            }
            if !model_ids.insert(&m.id) {
                bad("duplicate model id".into());
            }
            if m.abilities.is_empty() {
                bad("no abilities".into());
            }
            if m.variants.is_empty() {
                bad("no variants".into());
            }
            let makes_images = m.abilities.contains(&Ability::Image);
            let is_diffusion = matches!(m.sizing, Sizing::Diffusion { .. });
            if makes_images != is_diffusion {
                bad("image ability and diffusion sizing must go together".into());
            }
            for (label, date) in [("added", &m.added), ("review_by", &m.review_by)] {
                if !is_iso_date(date) {
                    bad(format!("{label} is not a YYYY-MM-DD date: {date}"));
                }
            }
            let mut variant_ids = HashSet::new();
            for v in &m.variants {
                if !is_safe_name(&v.id) {
                    bad(format!("variant id is not a safe name: {}", v.id));
                }
                if !variant_ids.insert(&v.id) {
                    bad(format!("duplicate variant id {}", v.id));
                }
                if v.file(FileRole::Weights).is_none() && v.file(FileRole::DiffusionModel).is_none() {
                    bad(format!("variant {} has no main file", v.id));
                }
                if m.abilities.contains(&Ability::Vision)
                    && m.engine == EngineKind::LlamaCpp
                    && v.file(FileRole::VisionProjector).is_none()
                {
                    bad(format!("variant {} needs a vision projector", v.id));
                }
                for f in &v.files {
                    if f.bytes == 0 {
                        bad(format!("{} has no size", f.path));
                    }
                    if !is_hex(&f.sha256, 64) {
                        bad(format!("{} has no valid SHA-256", f.path));
                    }
                    if !is_hex(&f.revision, 40) {
                        bad(format!("{} is not pinned to a commit", f.path));
                    }
                    if !is_safe_path(&f.path) {
                        bad(format!("unsafe file path: {}", f.path));
                    }
                    let mut repo = f.repo.split('/');
                    let ok = repo.next().is_some_and(is_safe_name)
                        && repo.next().is_some_and(is_safe_name)
                        && repo.next().is_none();
                    if !ok {
                        bad(format!("repository is not owner/name: {}", f.repo));
                    }
                }
            }
        }
        out
    }
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_safe_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('.')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn is_safe_path(s: &str) -> bool {
    !s.is_empty() && s.split('/').all(is_safe_name)
}

fn is_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            _ => c.is_ascii_digit(),
        })
}
