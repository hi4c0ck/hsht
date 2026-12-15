//! Burst/spam stress for the pee cold path (stage 3, regulator probe).
//!
//! No graph needed — events are applied directly onto one branch.
//! Scenarios pour event floods in different batch shapes, with the
//! traffic regulator OFF vs ON:
//!   - agent drip: 4000 agent-tier +1 events, applies of 25 (steady
//!     orchestrator loop; winsorize never triggers, equilibrium +
//!     hot-shed are what bind);
//!   - agent burst: same flood applied in batches of 500 (lazy applier;
//!     winsorize binds);
//!   - user burst: 500 user-tier +1 events in one batch.
//!
//! Reported: final/max prior of the flooded branch. Analytic ceilings
//! (forgetting fuse): agent flood m* = 1 + delta*0.25/lambda = 1.5
//! (p=0.60) at delta=0.02, lambda=0.01; user flood m* = 3 (p=0.75).
//!
//! Run: cargo run --release -p hsht-pwe --example burst_bench [--json]

use hsht_core::NodeId;
use hsht_pwe::{EvalSource, LearnParams, PweStore, RouteEventDraft};
use serde_json::json;
use std::path::PathBuf;

struct Fixture {
    cache: PathBuf,
    root: NodeId,
    pipe: NodeId,
}

fn build_fixture() -> Fixture {
    let cache = std::env::temp_dir().join(format!("hsht-pwe-burst-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache);
    std::fs::create_dir_all(&cache).unwrap();
    Fixture {
        cache,
        root: NodeId::new_v7(),
        pipe: NodeId::new_v7(),
    }
}

fn prior_of(store: &PweStore, from: NodeId, to: NodeId) -> f64 {
    store
        .snapshot()
        .weights
        .get(&from.to_string())
        .and_then(|r| r.get(&to.to_string()))
        .map(|e| e.p as f64)
        .unwrap_or(0.5)
}

fn run_scenario(
    label: &str,
    regulator: bool,
    total: usize,
    batch: usize,
    source: EvalSource,
    fx: &Fixture,
) -> (f64, f64) {
    let dir = fx
        .cache
        .join(format!("{label}-{}", if regulator { "on" } else { "off" }));
    let mut store = PweStore::open(&dir).unwrap();
    store.set_learn_params(LearnParams {
        regulator,
        ..Default::default()
    });
    let mut max_p = 0.5f64;
    let mut remaining = total;
    let mut n = 0usize;
    while remaining > 0 {
        let this = batch.min(remaining);
        for _ in 0..this {
            store
                .record_event(RouteEventDraft {
                    query: format!("flood {n}"),
                    hops: vec![(fx.root, fx.pipe)],
                    source,
                    eval: 1.0,
                })
                .unwrap();
            n += 1;
        }
        store.apply_pending().unwrap();
        max_p = max_p.max(prior_of(&store, fx.root, fx.pipe));
        remaining -= this;
    }
    (prior_of(&store, fx.root, fx.pipe), max_p)
}

fn main() {
    let json_out = std::env::args().any(|a| a == "--json");
    let fx = build_fixture();
    let scenarios: [(&str, usize, usize, EvalSource); 3] = [
        ("agent-drip-25", 4000, 25, EvalSource::Agent),
        ("agent-burst-500", 4000, 500, EvalSource::Agent),
        ("user-burst-500", 500, 500, EvalSource::User),
    ];
    let mut rows = Vec::new();
    println!("burst bench (regulator off vs on; flooded branch = pipe)");
    println!(
        "{:<16} {:>10} {:>10} {:>10} {:>10}",
        "scenario", "off p", "off max", "on p", "on max"
    );
    for (label, total, batch, source) in scenarios {
        let (off_p, off_max) = run_scenario(label, false, total, batch, source, &fx);
        let (on_p, on_max) = run_scenario(label, true, total, batch, source, &fx);
        println!(
            "{:<16} {:>10.3} {:>10.3} {:>10.3} {:>10.3}",
            label, off_p, off_max, on_p, on_max
        );
        rows.push(json!({
            "scenario": label, "regulator_off_p": off_p, "regulator_off_max": off_max,
            "regulator_on_p": on_p, "regulator_on_max": on_max,
        }));
    }
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({"rows": rows})).unwrap()
        );
    }
}
