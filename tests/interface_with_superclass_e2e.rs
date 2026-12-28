//! An interface may not name a class as a supertype, `kotlin.Any` included. From 2.5 kotlinc
//! accepts a typealias of `Any` there, and nothing else.

use super::common;
use krusty::kotlin_version::KotlinVersion;

const SOURCE: &str = "\
typealias Base = Any
open class Open
object Single

interface Direct : Any
interface Qualified : kotlin.Any
interface Aliased : Base
interface OfOpen : Open
interface OfObject : Single
";

fn check_like_kotlinc(release: KotlinVersion) {
    let work = common::scratch_dir().expect("allocate a scratch directory");
    let text = |name: &str| work.join(name).to_string_lossy().into_owned();
    std::fs::write(work.join("Source.kt"), SOURCE).expect("write the source");
    let command_line = |output: &str| vec![text("Source.kt"), "-d".into(), text(output)];
    let (kotlinc_code, kotlinc_stderr) = common::kotlinc_server::kotlinc_compile_for_release(
        &release.to_string(),
        &command_line("kotlinc"),
    )
    .expect("the reference kotlinc is available");
    let krusty = std::process::Command::new(common::krusty_binary())
        .arg(format!("-Xkotlin-reference-version={release}"))
        .args(command_line("krusty"))
        .output()
        .expect("run krusty");
    common::assert_same_cli_diagnostic_stream(&krusty, kotlinc_code, &kotlinc_stderr, &work, &[]);
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn a_2_4_interface_rejects_every_class_supertype_like_kotlinc() {
    check_like_kotlinc(KotlinVersion::V2_4_21);
}

#[test]
fn a_2_5_interface_accepts_only_an_alias_of_any_like_kotlinc() {
    check_like_kotlinc(KotlinVersion::V2_5_0);
}
