//! The list of models Backbone may recommend.

use crate::{Ability, Document};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Catalog {
    pub schema: String,
    /// ISO date of the last edit.
    pub updated: String,
    pub models: Vec<Model>,
}

impl Document for Catalog {
    const SCHEMA: &'static str = "backbone.catalog/2";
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
    /// Only for a model that thinks before every answer and cannot be told to leave it out: the most
    /// tokens of thoughts when nobody asked for any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unasked_thoughts: Option<u32>,
    /// Whether it is good and fast enough with Backbone is still to be found out. It is
    /// offered where it is better than the recommended model, and never recommended.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on_trial: bool,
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
    /// Address of rules about what the model may be used for, when the publisher has some beside the
    /// licence. People see it before the download.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_policy: Option<String>,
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
    /// `None` when the rank is Backbone's own judgement and nothing else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test: Option<PublicTest>,
}

/// A test that others have run and published.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PublicTest {
    pub name: String,
    /// What was tested, as in "coding and office tasks at the highest effort".
    pub what: String,
    /// ISO date. Such lists change.
    pub read_on: String,
    pub url: String,
    /// The points of exactly these files, by the id of the variant.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub points: BTreeMap<String, String>,
    /// For variants without points: what it says about other files of the same model. A sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_files: Option<String>,
}

impl Quality {
    /// What the place of a model among the others rests on.
    pub fn grounds(&self, variant: &str) -> String {
        let Some(t) = &self.test else {
            return "Its place among the models is Backbone's own judgement, from size and generation. It is \
                    no benchmark."
                .into();
        };
        let list = format!("the {} ({}, read on {})", t.name, t.what, t.read_on);
        match (t.points.get(variant), &t.other_files) {
            (Some(points), _) => format!("{points} points in {list}."),
            (None, Some(others)) => format!("This file is not in {list}. {others}"),
            (None, None) => format!("This file is not in {list}."),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Variant {
    /// Unique within the model, for example `q4_k_m`.
    pub id: String,
    /// A model split into parts lists them in order, under the same role.
    pub files: Vec<ModelFile>,
    /// Date and machine of a successful load by a Backbone maintainer. `None` means that nobody
    /// has run it yet, and users are told so.
    #[serde(default)]
    pub load_tested: Option<String>,
    /// A smaller file of the same model that did as well in tests, by its id. This one is then only used
    /// when somebody asks for it. `None` means that the larger file counts as the better one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_better_than: Option<String>,
    /// Recommended only on a graphics card with memory of its own, because nobody has measured it
    /// elsewhere. In shared memory and on the processor the next larger file counts as the smallest one.
    /// Whoever has no other file of the model gets this one anywhere.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_memory_only: bool,
    /// The table for reading words, for a model without experts. The engine reads it from RAM one row at a
    /// time, also when the rest is on a graphics card. 0 when the same table is used for writing words.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub word_table_bytes: u64,
    /// Only for mixture-of-experts models. For the others, every byte of the weights is in memory
    /// and is read for each token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<Parts>,
}

/// What the weights of a mixture-of-experts model are made of. The rest of the weights is read for
/// every token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Parts {
    /// A table that the engine reads from the drive row by row while it writes.
    pub on_drive_bytes: u64,
    /// Layers for guessing several tokens ahead. The engine skips them unless it is told to use them.
    pub unused_bytes: u64,
    /// Read one row at a time, and always from RAM.
    pub embedding_bytes: u64,
    pub expert_bytes: u64,
    /// How many layers have experts.
    pub expert_layers: u32,
    /// Layers differ in size. This many bytes leave a graphics card with each one, or more.
    pub smallest_expert_layer_bytes: u64,
    /// Experts in each layer, and how many of them work on one token.
    pub experts: u32,
    pub experts_used: u32,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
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

    fn weights(&self) -> u64 {
        self.files.iter().filter(|f| f.role == FileRole::Weights).map(|f| f.bytes).sum()
    }

    /// The part of the files that has to be in memory.
    pub fn loaded_bytes(&self) -> u64 {
        let left_out = self.parts.as_ref().map_or(0, |p| p.on_drive_bytes.saturating_add(p.unused_bytes));
        self.total_bytes().saturating_sub(left_out)
    }

    /// The part of them that stays in RAM when the rest is on a graphics card.
    pub fn always_in_ram(&self) -> u64 {
        self.parts.as_ref().map_or(self.word_table_bytes, |p| p.embedding_bytes)
    }

    /// Bytes of weights that are read to write one token.
    pub fn read_per_token(&self) -> u64 {
        let Some(p) = &self.parts else { return self.weights().saturating_sub(self.word_table_bytes) };
        let some = [p.on_drive_bytes, p.unused_bytes, p.embedding_bytes, p.expert_bytes];
        let always = some.iter().fold(self.weights(), |left, b| left.saturating_sub(*b));
        always + p.used(p.expert_bytes)
    }

    pub fn file(&self, role: FileRole) -> Option<&ModelFile> {
        self.files.iter().find(|f| f.role == role)
    }
}

impl Parts {
    /// The share of these experts that works on one token.
    pub fn used(&self, bytes: u64) -> u64 {
        (bytes as f64 * f64::from(self.experts_used) / f64::from(self.experts.max(1))) as u64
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
            if m.unasked_thoughts == Some(0) {
                bad("a model that always thinks needs some tokens for it".into());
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
            if m.licence.usage_policy.as_ref().is_some_and(|url| !url.starts_with("https://")) {
                bad("the usage policy is not an https address".into());
            }
            if let Some(t) = &m.quality.test {
                if !t.url.starts_with("https://") || !is_iso_date(&t.read_on) {
                    bad("the public test needs an https address and a YYYY-MM-DD date".into());
                }
                for (id, points) in &t.points {
                    if m.variant(id).is_none() || points.parse::<f64>().is_err() {
                        bad(format!("the public test has no number for a variant {id}"));
                    }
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
                if let Some(other) = &v.no_better_than {
                    // A smaller one fits wherever this one does, so nobody is left without a model.
                    let found = m.variant(other).filter(|o| o.no_better_than.is_none());
                    if found.is_none_or(|o| o.total_bytes() >= v.total_bytes()) {
                        bad(format!("variant {} names no smaller file that is as good", v.id));
                    }
                }
                if v.word_table_bytes >= v.weights().max(1) || (v.parts.is_some() && v.word_table_bytes > 0) {
                    bad(format!("the table of words of variant {} is not right", v.id));
                }
                if let Some(p) = &v.parts {
                    let sum = [p.on_drive_bytes, p.unused_bytes, p.embedding_bytes, p.expert_bytes]
                        .iter()
                        .try_fold(0u64, |sum, b| sum.checked_add(*b));
                    let layers = p.smallest_expert_layer_bytes.checked_mul(p.expert_layers.into());
                    if sum.is_none_or(|sum| sum > v.weights())
                        || layers.is_none_or(|all| all == 0 || all > p.expert_bytes)
                        || !(1..=p.experts).contains(&p.experts_used)
                    {
                        bad(format!("the parts of variant {} do not add up", v.id));
                    }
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
