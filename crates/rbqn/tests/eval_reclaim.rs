//! #174: `Bqn::eval` keeps nothing of what the self-hosted compiler builds, and the
//! compiled program owns its constants. Runs under the quarantine, so an array freed while
//! something still reads it panics ("use after free"), and an id of a freed function is
//! never given to another one. One test: the live counters are process-global.
use rbqn::Bqn;
use rbqn_core::live_arrays;
use rbqn_vm::derive::derived_live;

fn fmt(b: &Bqn, src: &str) -> String {
    b.eval(src).unwrap().fmt()
}

#[test]
fn eval_frees_what_the_compiler_built() {
    // SAFETY: first statement of the only test in this binary; no other thread exists yet.
    unsafe { std::env::set_var("RBQN_QUARANTINE", "1") };
    let b = Bqn::new().unwrap();
    assert!(rbqn_core::arrstore::quarantine_enabled());

    // Arrays and derived objects 50 evaluations keep.
    let kept = |src: &str, ok: bool| {
        let run = || assert_eq!(b.eval(src).is_ok(), ok, "{src}");
        run();
        let before = (live_arrays(), derived_live());
        (0..50).for_each(|_| run());
        (live_arrays() as i64 - before.0 as i64, derived_live() as i64 - before.1 as i64)
    };
    // On main each eval of `1` kept 1198 arrays and 684 derived objects.
    assert_eq!(kept("1", true), (0, 0));
    assert_eq!(kept("a ← 2 ⋄ b ← a + 1 ⋄ a × b", true), (0, 0));
    assert_eq!(kept("≠ \"a string constant\"", true), (0, 0));
    // A compile error frees as much as a success. The thrown message stays.
    for src in ["1 +", "(", "a ← ", "x"] {
        let (arrays, derived) = kept(src, false);
        assert!(arrays <= 5 * 50 && derived == 0, "{src}: kept {arrays} arrays, {derived} derived");
    }
    // A block still keeps its own code and scope (#161), not the compiler's.
    let (arrays, derived) = kept("{𝕩+1} 3", true);
    assert!(arrays <= 10 * 50 && derived <= 2 * 50, "block: kept {arrays} arrays, {derived} derived");

    // The program is gone when its result is read: constants leave with a count of their own.
    let churn = || (0..5).for_each(|_| assert!(b.eval("\"churn\"∾⟨1, \"x\"⟩").is_ok()));
    let read_later = |src: &str, want: &str| {
        let v = b.eval(src).unwrap();
        churn();
        assert_eq!(v.fmt(), want, "{src}");
    };
    read_later("\"abc\"", "\"abc\"");
    read_later("⟨\"abc\", ⟨1, \"de\"⟩⟩", "⟨ \"abc\" ⟨ 1 \"de\" ⟩ ⟩");
    read_later("{𝕊: \"abc\"} 0", "\"abc\"");
    read_later("x ← \"abc\" ⋄ {𝕊: x} 0", "\"abc\"");
    read_later("⊑ ⟨\"abc\", 1⟩", "\"abc\"");
    read_later("{𝕩}¨ ⟨\"ab\", \"cd\"⟩", "⟨ \"ab\" \"cd\" ⟩");
    read_later("\"abc\"˙ 0", "\"abc\"");
    read_later("(\"ab\"⊸∾) \"cd\"", "\"abcd\"");
    read_later("⌽⌾(1⊸↓) \"abcd\"", "\"adcb\"");
    read_later("+`⁼ 1‿3‿6", "⟨ 1 2 3 ⟩");
    read_later("{a ⇐ \"field\"}.a", "\"field\"");

    // Functions outlive the program that made them.
    let f = b.eval("s ← \"kept\" ⋄ {s ∾ 𝕩}").unwrap();
    churn();
    assert_eq!(b.call1(&f, &b.eval("\"!\"").unwrap()).unwrap().fmt(), "\"kept!\"");

    // System values are built once, on first use inside a compile, and cached.
    for _ in 0..3 {
        assert_eq!(fmt(&b, "•math.Sin 0"), "0");
        assert_eq!(fmt(&b, "≠ •primitives"), "64");
        assert_eq!(fmt(&b, "(•MakeRand 1).Range 1"), "0");
        assert_eq!(fmt(&b, "2 •bit._cast"), fmt(&b, "2 •bit._cast"));
        churn();
    }

    // The compiler inside a program, inside a program.
    assert_eq!(fmt(&b, "•BQN \"•BQN \"\"1 + 2\"\"\""), "3");
    assert_eq!(fmt(&b, "•BQN¨ ⟨\"\"\"ab\"\"\", \"⟨1, \"\"c\"\"⟩\"⟩"), "⟨ \"ab\" ⟨ 1 \"c\" ⟩ ⟩");
    assert_eq!(fmt(&b, "f ← •BQN \"{𝕩 ∾ \"\"z\"\"}\" ⋄ F \"y\""), "\"yz\"");
    assert_eq!(fmt(&b, "•BQN⎊{𝕊: 0} \"1 +\""), "0");
    assert_eq!(fmt(&b, "{𝕊: •BQN⎊{𝕊: •CurrentError @} \"(\"}¨ ↕3 ⋄ 0"), "0");
    // A persistent •ReBQN scope: names and values carry over from line to line.
    assert_eq!(fmt(&b, "r ← •ReBQN {repl ⇐ \"loose\"} ⋄ R \"a ← \"\"hey\"\"\" ⋄ R \"b ← a ∾ a\" ⋄ R \"a ↩ 0\" ⋄ R \"b\""), "\"heyhey\"");
    // A compiler generated for other primitives.
    assert_eq!(fmt(&b, "r ← •ReBQN {primitives ⇐ ⟨'+'‿×, '¨'‿¨⟩} ⋄ R \"3 +¨ 4‿5\""), "⟨ 12 15 ⟩");
}
