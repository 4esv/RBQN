//! Blocks nested past the inline scope chain (8 scopes), and header retries there.

use std::process::Command;

#[test]
fn deep_blocks_read_write_and_retry_every_depth() {
    // Twelve nested one-argument blocks; the innermost reads every level, and its first
    // body fails a header and a predicate after a closure captured the scope.
    let names: Vec<char> = ('a'..='l').collect();
    let mut src = String::new();
    for n in &names {
        src += &format!("{{{n}←𝕩 ⋄ ");
    }
    src += "r←{𝕊 99: 0; 𝕊 y: Cap←{𝕊 ·: y} ⋄ 0>Cap 0 ? 0; 𝕊 y: a↩100 ⋄ y+a+b+c+d+e+f+g+h+i+j+k+l} 1 ⋄ r+a";
    for i in (1..=names.len()).rev() {
        src += &format!("}} {i}");
    }
    let out = Command::new(env!("CARGO_BIN_EXE_rbqn")).args(["-p", &src]).output().unwrap();
    // y + 100 + (2+…+12) + 100
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "278", "{}", String::from_utf8_lossy(&out.stderr));
}
