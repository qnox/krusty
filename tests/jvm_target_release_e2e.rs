//! The `-jvm-target` values each reference release accepts: kotlinc 2.5 adds 27 and 28 to the
//! 1.8 and 9 through 26 that 2.4 takes. For each release, kotlinc's verdict and the class-file
//! version it writes must equal what krusty's target table says.

use super::common;

const SOURCE: &str = "fun answer(): Int = 42\n";

/// kotlinc `release` compiling `SOURCE` for `target`: the class-file major version it writes, or
/// its diagnostics when it refuses the target.
fn kotlinc_outcome(release: &str, target: &str) -> Result<u16, String> {
    let work = common::scratch_dir().expect("scratch directory");
    let source = work.join("Answer.kt");
    std::fs::write(&source, SOURCE).unwrap();
    let out = work.join("out");
    let arguments = vec![
        source.to_string_lossy().into_owned(),
        "-jvm-target".to_string(),
        target.to_string(),
        "-d".to_string(),
        out.to_string_lossy().into_owned(),
    ];
    let (code, diagnostics) =
        common::kotlinc_server::kotlinc_compile_for_release(release, &arguments)
            .unwrap_or_else(|| panic!("kotlinc {release} is provisioned"));
    let outcome = if code == 0 {
        let class = std::fs::read(out.join("AnswerKt.class")).expect("the facade class");
        Ok(u16::from_be_bytes([class[6], class[7]]))
    } else {
        Err(diagnostics.trim().to_string())
    };
    let _ = std::fs::remove_dir_all(work);
    outcome
}

fn assert_targets_match_kotlinc(release: krusty::kotlin_version::KotlinVersion) {
    let name = release.to_string();
    for target in ["1.8", "9", "21", "26", "27", "28", "29", "1.6", "8"] {
        let expected = krusty_jvm::jvm_target::class_major(target, release)
            .map_err(|message| format!("error: {message}"));
        assert_eq!(
            expected,
            kotlinc_outcome(&name, target),
            "-jvm-target {target} under kotlinc {name}"
        );
    }
}

#[test]
fn jvm_targets_through_26_match_kotlinc_2_4() {
    assert_targets_match_kotlinc(krusty::kotlin_version::KotlinVersion::V2_4_21);
}

#[test]
fn jvm_targets_27_and_28_match_kotlinc_2_5() {
    assert_targets_match_kotlinc(krusty::kotlin_version::KotlinVersion::V2_5_0_RC2);
}
