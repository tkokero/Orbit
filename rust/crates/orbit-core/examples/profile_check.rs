use orbit_core::{library::merge_library, profile::Profile};
use serde_json::{Value, json};
fn main() {
    let root = std::env::args()
        .nth(1)
        .expect("Pass an isolated profile copy");
    let p = Profile::open(std::path::Path::new(&root)).expect("Profile validation failed");
    let mut records = p.cache["records"].as_array().unwrap().clone();
    records.extend(p.library["imports"].as_array().unwrap().iter().cloned());
    let games = merge_library(&records, &p.library["preferences"]).unwrap();
    if std::env::args().any(|arg| arg == "--games") {
        println!("{}", json!({"games":games}));
        return;
    }
    let themes: Value =
        serde_json::from_str(p.ui["values"]["orbit-themes-v1"].as_str().unwrap_or("{}")).unwrap();
    println!(
        "{}",
        json!({"passed":true,"readOnly":true,"recordCount":records.len(),"mergedCount":games.len(),"interfacePreferenceCount":p.ui["values"].as_object().unwrap().len(),"activeTheme":themes["active"],"customThemes":themes["custom"].as_array().map_or(0,Vec::len),"startup":p.ui["values"]["orbit-startup-style"]})
    );
}
