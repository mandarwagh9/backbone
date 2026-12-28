//! Prints everything the probe found: `cargo run -p backbone-probe --example detect`

use backbone_schemas::Document;

fn main() {
    backbone_probe::init();
    let start = std::time::Instant::now();
    let d = backbone_probe::detect(&std::env::temp_dir());
    println!("{}\n{:#?}\ntook {:?}", d.profile.to_json(), d.live, start.elapsed());
}
