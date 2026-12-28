//! Output that nobody reads to the end, as with `backbone list | head`.

use std::process::{Command, Stdio};

#[test]
fn a_reader_that_leaves_early_is_no_crash() {
    let home = std::env::temp_dir().join(format!("backbone-pipes-{}", std::process::id()));
    let profile = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/profiles/sim-gpu-24gb.json");
    for args in [&["list"][..], &["plan", "--profile", profile], &["agent", "templates"]] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_backbone"))
            .args(args)
            .env("BACKBONE_HOME", &home)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        let end = child.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&end.stderr);
        assert!(end.status.success() && said.is_empty(), "{args:?}: {said}");
    }
}
