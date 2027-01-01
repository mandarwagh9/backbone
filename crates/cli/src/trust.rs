//! The first answer of a model on a computer. An engine can start, report that all is well and then
//! write nothing, or one sign over and over. That comes from the driver, the card or the model, so each
//! combination is asked one question before it is used, and what passed is remembered.

use crate::{paths, progress};
use backbone_engines::{Release, llama};
use backbone_schemas::{Pick, Placement, Profile};
use backbone_tuner::{Records, key};
use serde_json::json;
use std::{collections::HashSet, sync::Mutex};

const QUESTION: &str = "What is the capital of France? Answer in one word.";
const LONGEST: u32 = 24;

/// What failed here since the program started: `model:variant`, and whether it ran on a graphics card.
static GARBLED: Mutex<Vec<(String, bool)>> = Mutex::new(Vec::new());
/// Models that failed everywhere, with the reason. A request without a name does not get them.
static LEFT_OUT: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

fn name(pick: &Pick) -> String {
    format!("{}:{}", pick.model_id, pick.variant_id)
}

fn locked<T>(list: &'static Mutex<Vec<T>>) -> std::sync::MutexGuard<'static, Vec<T>> {
    list.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether its answer made no sense on a graphics card, or on the processor.
pub fn garbled(pick: &Pick, on_card: bool) -> bool {
    locked(&GARBLED).contains(&(name(pick), on_card))
}

pub fn leave_out(pick: &Pick, why: &str) {
    let mut list = locked(&LEFT_OUT);
    list.retain(|(n, _)| *n != name(pick));
    list.push((name(pick), why.into()));
}

pub fn is_left_out(model: &str, variant: &str) -> bool {
    locked(&LEFT_OUT).iter().any(|(n, _)| *n == format!("{model}:{variant}"))
}

/// Why the last model was left out.
pub fn last_reason() -> Option<String> {
    locked(&LEFT_OUT).last().map(|(_, why)| why.clone())
}

/// Asks one question, unless this model has passed on this hardware with this engine.
pub fn check(
    server: &mut llama::Server,
    profile: &Profile,
    place: &Placement,
    pick: &Pick,
    engine: &Release,
) -> Result<(), String> {
    let on_card = *place != Placement::Cpu;
    let engine_name = format!("{} {}", engine.name, engine.version);
    let layers = if on_card { pick.expert_layers_in_ram } else { 0 };
    let key = key(profile, place, layers, &engine_name, &pick.model_id, &pick.variant_id);
    let file = paths::first_answers();
    if Records::<bool>::load(&file).get(&key) == Some(&true) {
        return Ok(());
    }
    // A CUDA engine prepares its code for an older card now. On a Tesla T4 that took up to 169 seconds.
    progress::say("First use here: one short question as a test. On some graphics cards this takes minutes.");
    let limit = server.thinking().room_for(LONGEST);
    let reply = server.chat(&[json!({ "role": "user", "content": QUESTION })], Some(limit), &mut |_| {})?;
    // A model that always thinks may not have come to its answer.
    let wrote = if reply.text.trim().is_empty() { &reply.thoughts } else { &reply.text };
    if makes_no_sense(wrote) {
        locked(&GARBLED).push((name(pick), on_card));
        let got = match wrote.trim() {
            "" => "an empty answer".to_string(),
            text => format!("only {:?}", text.chars().take(12).collect::<String>()),
        };
        let causes =
            if on_card { "the engine, the graphics driver or the model" } else { "the engine or the model" };
        return Err(format!(
            "{} was loaded, and gave {got} to a simple question. The fault is in {causes} ({engine_name})",
            name(pick)
        ));
    }
    // Asking again next time costs a second, so a full drive is no reason to fail.
    let _ = Records::load(&file).save(&file, key, true);
    locked(&GARBLED).retain(|g| *g != (name(pick), on_card));
    locked(&LEFT_OUT).retain(|(n, _)| *n != name(pick));
    Ok(())
}

/// Nothing at all, no letter or digit, or one or two signs over and over. A wrong answer is not the
/// engine's fault and passes.
fn makes_no_sense(text: &str) -> bool {
    let signs: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    let kinds: HashSet<&char> = signs.iter().collect();
    !signs.iter().any(|c| c.is_alphanumeric()) || (signs.len() >= 8 && kinds.len() <= 2)
}

#[cfg(test)]
mod tests {
    use super::makes_no_sense;

    #[test]
    fn only_garbage_is_garbage() {
        for good in ["Paris", "Paris.", "**Paris**", "The capital is Lyon.", "\u{5df4}\u{9ece}", "42", "aaa"]
        {
            assert!(!makes_no_sense(good), "{good}");
        }
        for bad in ["", " \n", "////////////", "/", "@@@", "G G G G G G G G G", "\u{fffd}\u{fffd}"] {
            assert!(makes_no_sense(bad), "{bad:?}");
        }
    }
}
