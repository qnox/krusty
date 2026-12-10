//! `(val a, val b) = expression` without `NameBasedDestructuring` is the language-version
//! diagnostic kotlinc reports on each `val`. It is not a parse error: a parse error drops the
//! file's signatures, and capture discovery then panics with "checked class has a collected
//! signature" on the file's anonymous object.

use super::common;
use krusty::features::{LangFeatures, Session};
use krusty::frontend::{analyze_source_set_in, PlatformProvider, SourceInput};
use krusty::kotlin_version::{environment_release, KotlinVersion};
use krusty::language_version::LanguageVersion;
use krusty::libraries::EmptySymbolSource;

const SOURCE: &str = "\
data class Pair2(val a: Int, val b: Int)\n\
interface Marker\n\
fun select(): Any {\n\
(val a, val b) = Pair2(1, 2)\n\
return object : Marker {}\n\
}\n\
";

#[test]
fn full_form_destructure_reports_the_language_version() {
    let mut diagnostics = krusty::diag::DiagSink::new();
    let release = environment_release();
    let legacy = LanguageVersion::V2_4;
    let features = LangFeatures::for_release(release, legacy, legacy);
    let analysis = analyze_source_set_in(
        &[SourceInput::kotlin(SOURCE)],
        PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::from(features),
        &mut diagnostics,
    );
    assert!(analysis.types[0].is_some());
    let rendered = diagnostics.render("Full.kt", SOURCE);
    assert_eq!(
        rendered,
        "\
Full.kt:4:2: error: the feature \"name based destructuring\" is only available since language version 2.5
(val a, val b) = Pair2(1, 2)
 ^^^
Full.kt:4:9: error: the feature \"name based destructuring\" is only available since language version 2.5
(val a, val b) = Pair2(1, 2)
        ^^^
"
    );
    let sources = [("Full.kt", SOURCE)];
    common::assert_errors_match_kotlinc(&sources, &["-language-version", "2.4"].map(str::to_owned));
    if release >= KotlinVersion::V2_5_0 {
        common::assert_sources_accepted_like_kotlinc(&sources, &[]);
    }
}
