//! A typealias can hide the `?` of a nullable supertype. kotlinc reports it at the supertype and
//! keeps checking the classifier's hierarchy.

use super::common;
use krusty::kotlin_version::KotlinVersion;

const SOURCE: &str = "\
interface Named
open class Open
typealias AnyOrNull = Any?
typealias NamedOrNull = Named?
typealias OpenOrNull = Open?

class Bare : AnyOrNull
class Called : AnyOrNull()
class Extends : OpenOrNull()
class Implements : NamedOrNull
interface Widens : AnyOrNull
interface Narrows : NamedOrNull
object Single : NamedOrNull
enum class Entries : NamedOrNull { ONE }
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
fn a_2_4_nullable_alias_supertype_is_reported_like_kotlinc() {
    check_like_kotlinc(KotlinVersion::V2_4_21);
}

#[test]
fn a_2_5_nullable_alias_supertype_is_reported_like_kotlinc() {
    check_like_kotlinc(KotlinVersion::V2_5_0);
}
