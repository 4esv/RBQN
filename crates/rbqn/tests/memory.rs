//! Memory stays flat over a loop of temporaries (#124) and over repeated compiles (#174).
//! What a freed compile must keep readable is checked in nested_reclaim.rs, under the
//! quarantine. One test: the counters are process-global.
use rbqn::Bqn;
use rbqn_core::live_arrays;

/// Peak resident set of this process in MB; None where /proc is missing.
fn peak_mb() -> Option<usize> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let kb = s.lines().find_map(|l| l.strip_prefix("VmHWM:")?.trim().strip_suffix("kB"))?;
    Some(kb.trim().parse::<usize>().ok()? / 1024)
}

#[test]
fn loops_and_compiles_stay_flat() {
    let b = Bqn::new().unwrap();
    // 20 000 tables of 100x100: 450 MB when temporaries were kept.
    assert_eq!(b.eval("{𝕊: ⊑ 1↑ +⌜˜ ↕100}¨ ↕20000 ⋄ 0").unwrap().to_f64(), Some(0.0));
    assert!(peak_mb().is_none_or(|mb| mb < 200), "the loop peaked at {:?} MB", peak_mb());

    // A compile left 1198 arrays and 250 KB behind; now only what its block refers to
    // (source text, positions, names).
    let before = live_arrays();
    for _ in 0..1000 {
        assert_eq!(b.eval("1").unwrap().to_f64(), Some(1.0));
    }
    let per = (live_arrays() - before) / 1000;
    assert!(per <= 10, "each eval of `1` kept {per} arrays");
    assert!(peak_mb().is_none_or(|mb| mb < 200), "1000 compiles peaked at {:?} MB", peak_mb());
}
