//! Checks the catalog that ships with Backbone.

use backbone_schemas::*;

fn shipped() -> Catalog {
    Catalog::from_json(include_str!("../../../catalog/catalog.json")).unwrap()
}

#[test]
fn the_catalog_is_sound() {
    assert_eq!(shipped().problems(), Vec::<String>::new());
}

#[test]
fn every_model_allows_commercial_use() {
    // Recommended models must be usable at work too.
    for m in shipped().models {
        assert_eq!(m.licence.commercial_use, CommercialUse::Yes, "{}", m.id);
    }
}

#[test]
fn every_ability_has_a_choice_small_enough_for_a_weak_computer() {
    let c = shipped();
    for ability in Ability::ALL {
        let smallest = c
            .models
            .iter()
            .filter(|m| m.abilities.contains(&ability))
            .flat_map(|m| &m.variants)
            .map(Variant::total_bytes)
            .min()
            .unwrap();
        assert!(smallest < 1_000_000_000, "smallest {ability} model is {smallest} bytes");
    }
}

#[test]
fn better_ranked_models_and_later_variants_are_larger() {
    // The planner walks down from the best. A smaller file further up would never be a step down.
    let c = shipped();
    for ability in Ability::ALL {
        let mut models: Vec<_> = c.models.iter().filter(|m| m.abilities.contains(&ability)).collect();
        models.sort_by_key(|m| m.quality.rank);
        assert!(models.windows(2).all(|w| w[0].quality.rank < w[1].quality.rank), "two {ability} models tie");
        for m in models {
            assert!(m.variants.windows(2).all(|w| w[0].total_bytes() < w[1].total_bytes()), "{}", m.id);
        }
    }
}

#[test]
fn split_models_list_their_parts_in_order() {
    for m in shipped().models {
        for v in &m.variants {
            let parts: Vec<_> = v.files.iter().filter(|f| f.path.contains("-of-")).collect();
            for (i, f) in parts.iter().enumerate() {
                assert!(f.path.contains(&format!("-{:05}-of-{:05}", i + 1, parts.len())), "{}", f.path);
            }
        }
    }
}
