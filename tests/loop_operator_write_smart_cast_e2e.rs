//! What an operator write in a loop leaves of a variable's smart cast.
//!
//! kotlinc and krusty compile the same source and the complete reports are compared.

use super::common;
use common::Reported;

/// Compile `files` with both compilers; return both complete error ledgers.
fn both(stem: &str, files: &[(&str, &str)]) -> (Vec<Reported>, Vec<Reported>) {
    let dir = common::scratch_dir().expect("scratch dir");
    let sources: Vec<std::path::PathBuf> = files
        .iter()
        .map(|(name, text)| {
            let path = dir.join(name);
            std::fs::write(&path, text).expect("write a fixture file");
            path
        })
        .collect();
    let reference_out = dir.join(format!("{stem}-reference"));
    std::fs::create_dir_all(&reference_out).expect("reference output directory");
    let mut reference_args = vec![
        "-d".to_string(),
        reference_out.to_string_lossy().into_owned(),
        "-cp".to_string(),
        common::stdlib_jar().to_string_lossy().into_owned(),
    ];
    reference_args.extend(
        sources
            .iter()
            .map(|source| source.to_string_lossy().into_owned()),
    );
    let (status, reference) =
        common::kotlinc_compile(&reference_args).expect("reference kotlinc available");
    let out = std::process::Command::new(common::krusty_binary())
        .args(["-no-stdlib", "-cp"])
        .arg(common::stdlib_jar())
        .arg("-d")
        .arg(dir.join(format!("{stem}-krusty")))
        .args(&sources)
        .output()
        .expect("run krusty");
    let mut krusty = String::from_utf8_lossy(&out.stdout).into_owned();
    krusty.push_str(&String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        status != 0,
        !out.status.success(),
        "the compilers disagree on whether this source is rejected\nreference:\n{reference}\nkrusty:\n{krusty}"
    );
    (common::reported(&reference), common::reported(&krusty))
}

#[test]
fn a_post_tested_loop_keeps_only_what_its_writes_prove() {
    let source = "class C {
    operator fun plus(i: Int): C? = null

    fun use(): Int = 1
}

fun stored(): Int {
    var x: C? = null
    x = C()
    do {
        x += 1
    } while (false)
    return x.use()
}

open class P {
    operator fun plus(i: Int): P = this
}

class Q : P() {
    fun only(): Int = 1
}

fun widened(n: Int): Int {
    var x: P = Q()
    if (x is Q) {
        do {
            x += 1
        } while (n > 0)
        return x.only()
    }
    return 0
}
";
    let (reference, krusty) = both("post_tested", &[("postTested.kt", source)]);
    assert_eq!(reference.len(), 2, "reference ledger: {reference:#?}");
    assert_eq!(reference, krusty);
}
