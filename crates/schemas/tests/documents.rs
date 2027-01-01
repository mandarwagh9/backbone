use backbone_schemas::*;

fn profile() -> Profile {
    Profile {
        schema: Profile::SCHEMA.into(),
        origin: Origin::Simulated { note: "unit test".into() },
        os: Os {
            family: OsFamily::Windows,
            version: Some("10.0".into()),
            arch: "x86_64".into(),
            glibc: None,
        },
        cpu: Cpu {
            name: "Test CPU".into(),
            physical_cores: None,
            logical_cores: 8,
            performance_cores: Some(4),
            features: vec!["avx2".into()],
        },
        ram: Ram { total_bytes: 16 << 30 },
        devices: vec![Device {
            id: "gpu0".into(),
            name: "Test GPU".into(),
            vendor: Vendor::Intel,
            kind: DeviceKind::Integrated,
            pci: Some(PciId { vendor: 0x8086, device: 0x7d55 }),
            driver: None,
            memory: DeviceMemory {
                shared_with_ram: true,
                usable_bytes: Some(9_556_658_012),
                set_aside_bytes: 134_217_728,
                basis: Some("vulkan.heap".into()),
                observations: vec![
                    Observation {
                        source: "wmi.adapter_ram".into(),
                        bytes: 2_147_479_552,
                        trust: Trust::Rejected,
                        note: Some("32-bit field".into()),
                    },
                    Observation {
                        source: "vulkan.heap".into(),
                        bytes: 9_556_658_012,
                        trust: Trust::Trusted,
                        note: None,
                    },
                ],
            },
            apis: vec!["vulkan".into()],
            cuda: None,
        }],
        warnings: vec![],
    }
}

fn file(role: FileRole, path: &str) -> ModelFile {
    ModelFile {
        role,
        repo: "owner/name".into(),
        revision: "a".repeat(40),
        path: path.into(),
        bytes: 10,
        sha256: "b".repeat(64),
    }
}

fn catalog() -> Catalog {
    Catalog {
        schema: Catalog::SCHEMA.into(),
        updated: "2026-12-22".into(),
        models: vec![Model {
            id: "test-model".into(),
            name: "Test".into(),
            publisher: "Nobody".into(),
            abilities: vec![Ability::Text, Ability::Vision],
            licence: Licence {
                id: "Apache-2.0".into(),
                commercial_use: CommercialUse::Yes,
                url: "https://example.com".into(),
                usage_policy: None,
            },
            engine: EngineKind::LlamaCpp,
            sizing: Sizing::Language { max_context_tokens: 4096, kv_bytes_per_token: 100, overhead_bytes: 5 },
            quality: Quality { rank: 1, basis: "test".into(), test: None },
            unasked_thoughts: None,
            on_trial: false,
            added: "2026-12-22".into(),
            review_by: "2027-03-22".into(),
            variants: vec![Variant {
                id: "q4_k_m".into(),
                files: vec![
                    file(FileRole::Weights, "model.gguf"),
                    file(FileRole::VisionProjector, "sub/mmproj.gguf"),
                ],
                ..Default::default()
            }],
        }],
    }
}

fn plan() -> Plan {
    Plan {
        schema: Plan::SCHEMA.into(),
        simulated: true,
        budget: Budget { bytes: 7 << 30, explanation: "test".into(), on_cards: true },
        picks: vec![Pick {
            ability: Ability::Text,
            model_id: "test-model".into(),
            variant_id: "q4_k_m".into(),
            engine: EngineKind::LlamaCpp,
            placement: Placement::Gpu { devices: vec!["gpu0".into()] },
            fits: true,
            memory_bytes: 25,
            expert_layers_in_ram: 0,
            pictures_in_ram: false,
            ram_bytes: 0,
            context_tokens: Some(4096),
            reason: "It fits.".into(),
            runner_up: None,
            measured: Some(Measurement {
                value: 24.0,
                unit: SpeedUnit::TokensPerSecond,
                runs: 3,
                date: "2026-12-22".into(),
                conditions: "test".into(),
            }),
            experimental: false,
        }],
        residency: Residency::TakeTurns,
        download_bytes: 20,
        notes: vec![],
        offer: None,
    }
}

#[test]
fn every_document_survives_a_round_trip() {
    assert_eq!(Profile::from_json(&profile().to_json()).unwrap(), profile());
    assert_eq!(Catalog::from_json(&catalog().to_json()).unwrap(), catalog());
    assert_eq!(Plan::from_json(&plan().to_json()).unwrap(), plan());
}

#[test]
fn a_document_of_another_kind_or_version_is_refused_by_name() {
    let err = Profile::from_json(&plan().to_json()).unwrap_err().to_string();
    assert_eq!(err, "expected a backbone.profile/1 document, found backbone.plan/1");

    // A future version may change any field, so the version has to be reported first.
    let future = r#"{ "schema": "backbone.profile/2", "cpu": 3 }"#;
    let err = Profile::from_json(future).unwrap_err().to_string();
    assert_eq!(err, "expected a backbone.profile/1 document, found backbone.profile/2");
}

#[test]
fn unknown_fields_are_ignored_so_old_readers_keep_working() {
    let text = profile().to_json().replacen('{', "{ \"added_later\": true,", 1);
    assert_eq!(Profile::from_json(&text).unwrap(), profile());
}

#[test]
fn a_sound_catalog_has_no_problems() {
    assert_eq!(catalog().problems(), Vec::<String>::new());
}

/// Applies one change to a sound catalog and returns the single problem it causes.
fn problem_after(change: impl FnOnce(&mut Model)) -> String {
    let mut c = catalog();
    change(&mut c.models[0]);
    let problems = c.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    problems.into_iter().next().unwrap()
}

#[test]
fn paths_that_leave_the_model_folder_are_caught() {
    for path in ["../evil.gguf", "/etc/passwd", "a/../../b", "C:\\x.gguf", "a\\b", "", "a//b", "c:x"] {
        let p = problem_after(|m| m.variants[0].files[0].path = path.into());
        assert!(p.contains("unsafe file path"), "{path}: {p}");
    }
}

#[test]
fn unpinned_or_unhashed_files_are_caught() {
    assert!(problem_after(|m| m.variants[0].files[0].revision = "main".into()).contains("pinned"));
    assert!(problem_after(|m| m.variants[0].files[0].sha256 = "abc".into()).contains("SHA-256"));
    assert!(problem_after(|m| m.variants[0].files[0].bytes = 0).contains("no size"));
}

#[test]
fn a_vision_model_without_its_projector_is_caught() {
    let p = problem_after(|m| {
        m.variants[0].files.pop();
    });
    assert!(p.contains("vision projector"), "{p}");
}

#[test]
fn duplicate_models_are_caught() {
    let mut c = catalog();
    c.models.push(c.models[0].clone());
    assert_eq!(c.problems(), ["test-model: duplicate model id"]);
}

/// The published JSON Schema files must match the Rust types.
/// Run with `UPDATE_SCHEMAS=1` to rewrite them after an intended change.
#[test]
fn json_schema_files_are_current() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("json");
    for (name, schema) in [
        ("profile.schema.json", schemars::schema_for!(Profile)),
        ("catalog.schema.json", schemars::schema_for!(Catalog)),
        ("plan.schema.json", schemars::schema_for!(Plan)),
    ] {
        let expected = serde_json::to_string_pretty(&schema).unwrap() + "\n";
        let path = dir.join(name);
        if std::env::var_os("UPDATE_SCHEMAS").is_some() {
            std::fs::write(&path, expected).unwrap();
            continue;
        }
        let found = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
        assert!(found == expected, "{name} is out of date, run with UPDATE_SCHEMAS=1");
    }
}
