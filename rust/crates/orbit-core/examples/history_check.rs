//! Read-only comparison helper. The input is a standalone, copied JSON history file.
use orbit_core::history::History;
use serde_json::Value;
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let file = args.get(1).expect("Pass a copied history path");
    let now: f64 = args
        .get(2)
        .expect("Pass the comparison timestamp")
        .parse()
        .unwrap();
    let data: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    let history = History::read(&data, now).unwrap();
    println!("{}", history.snapshot(args.get(3).map(String::as_str), now));
}
