//! Long-horizon weight dynamics sim (stage 3, million-scale question).
//!
//! Pure mass dynamics — no store, no publishes: one row of 8 branches,
//! routing choice ∝ prior × quality, eval = sign(quality − 1). At the
//! midpoint qualities are reversed (environment drift). Reports, per
//! (delta, lambda): pre-flip equilibrium of the best branch, recovery
//! time after the flip (events until the new-best branch's choice
//! share reaches half its pre-flip share), and end-state concentration
//! (top branch choice share). 300k row-events per config — equilibria
//! are reached (time constant ~1/lambda ≪ T); this is steady-state
//! behavior, not a startup transient.
//!
//! Run: cargo run --release -p hsht-pwe --example dynamics_sim [--json]

use serde_json::json;

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 11
    }
}

fn run(delta: f64, lambda: f64, total: usize) -> SimOut {
    const BRANCHES: usize = 8;
    let q_pre = [1.8, 1.4, 1.2, 1.0, 0.8, 0.6, 0.4, 0.2];
    let mut q = q_pre;
    let mut m = [1.0f64; BRANCHES];
    let mut rng = Lcg(7);
    let flip_at = total / 2;
    let prior = |mi: f64| mi / (1.0 + mi);
    let share = |m: &[f64; BRANCHES], q: &[f64; BRANCHES], i: usize, prior: &dyn Fn(f64) -> f64| {
        let tot: f64 = (0..BRANCHES).map(|j| prior(m[j]) * q[j]).sum();
        prior(m[i]) * q[i] / tot
    };
    let mut m_best_pre_flip = 0.0f64;
    let mut m_newbest_flip = 0.0f64;
    let mut recovery: Option<usize> = None;
    for t in 0..total {
        if t == flip_at {
            m_best_pre_flip = m[0];
            m_newbest_flip = m[BRANCHES - 1];
            q.reverse();
        }
        // choose branch ∝ prior * quality
        let weights: [f64; BRANCHES] = std::array::from_fn(|i| prior(m[i]) * q[i]);
        let tot: f64 = weights.iter().sum();
        let mut r = (rng.next() % 1_000_000) as f64 / 1_000_000.0 * tot;
        let mut chosen = BRANCHES - 1;
        for (i, w) in weights.iter().enumerate() {
            r -= w;
            if r <= 0.0 {
                chosen = i;
                break;
            }
        }
        // forgetting toward seed on every row event, then pour
        for mi in &mut m {
            *mi += lambda * (1.0 - *mi);
        }
        let eval = if q[chosen] >= 1.0 { 1.0 } else { -1.0 };
        m[chosen] = (m[chosen] + delta * eval).max(0.0);
        if t >= flip_at && recovery.is_none() {
            // mass-based recovery: new-best branch (index 7 after the
            // reverse) climbs halfway from its flip-time mass to the
            // old best branch's flip-time mass.
            let target = 0.5 * (m_best_pre_flip + m_newbest_flip);
            if m[BRANCHES - 1] >= target {
                recovery = Some(t - flip_at);
            }
        }
    }
    let top_share = (0..BRANCHES)
        .map(|i| share(&m, &q, i, &prior))
        .fold(0.0f64, f64::max);
    let best_mass_end = m[BRANCHES - 1];
    SimOut {
        delta,
        lambda,
        recovery_events: recovery,
        top_share_end: top_share,
        best_branch_mass_end: best_mass_end,
        best_branch_prior_end: prior(best_mass_end),
    }
}

struct SimOut {
    delta: f64,
    lambda: f64,
    recovery_events: Option<usize>,
    top_share_end: f64,
    best_branch_mass_end: f64,
    best_branch_prior_end: f64,
}

fn main() {
    let json_out = std::env::args().any(|a| a == "--json");
    let total = 300_000usize;
    println!("dynamics sim (8 branches, drift flip at {total}/2, user tier)");
    println!(
        "{:<8} {:<8} {:>14} {:>10} {:>12} {:>10}",
        "delta", "lambda", "recovery ev", "top-share", "best m end", "best p end"
    );
    let mut rows = Vec::new();
    for delta in [0.02f64, 0.05] {
        for lambda in [0.01f64, 0.03] {
            let out = run(delta, lambda, total);
            println!(
                "{:<8} {:<8} {:>14} {:>10.3} {:>12.2} {:>10.3}",
                out.delta,
                out.lambda,
                out.recovery_events
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "never".to_string()),
                out.top_share_end,
                out.best_branch_mass_end,
                out.best_branch_prior_end,
            );
            rows.push(json!({
                "delta": out.delta, "lambda": out.lambda,
                "recovery_events": out.recovery_events,
                "top_share_end": out.top_share_end,
                "best_branch_mass_end": out.best_branch_mass_end,
                "best_branch_prior_end": out.best_branch_prior_end,
            }));
        }
    }
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({"rows": rows})).unwrap()
        );
    }
}
