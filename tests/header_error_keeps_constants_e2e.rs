//! A declaration whose signature does not resolve is the only error it earns. Another declaration
//! that merely reads a `const val` in an annotation argument keeps its folded value, so the
//! compilation reports what kotlinc reports and nothing about the annotation.

use super::common;

const CONSTANT: &str = "package a.util\ninternal const val KEY: String = \"Authorization\"\n";
const READER: &str = "package a.api\n\
import a.util.KEY\n\
annotation class Header(val value: String)\n\
internal interface Api {\n    fun f(@Header(KEY) token: String): Int\n}\n";
const BROKEN: &str = "package a.other\nclass Y(val z: Missing)\n";

#[test]
fn an_unresolved_header_type_elsewhere_leaves_an_annotation_constant_argument_alone() {
    let sources = [
        ("Util.kt", CONSTANT),
        ("Api.kt", READER),
        ("Broken.kt", BROKEN),
    ];
    let dir = common::scratch_dir().expect("scratch directory");
    let paths = sources
        .iter()
        .map(|(name, source)| {
            let path = dir.join(name);
            std::fs::write(&path, source).expect("write source");
            path.to_string_lossy().into_owned()
        })
        .collect::<Vec<_>>();
    let mut arguments = vec![
        "-d".to_string(),
        dir.join("out").to_string_lossy().into_owned(),
        "-cp".to_string(),
        common::stdlib_jar().to_string_lossy().into_owned(),
    ];
    arguments.extend(paths);
    let (status, reference) =
        common::kotlinc_compile(&arguments).expect("reference kotlinc available");
    let _ = std::fs::remove_dir_all(&dir);
    let kotlinc = common::compiler_errors(&reference)
        .into_iter()
        .map(|diagnostic| {
            format!(
                "{}:{}:{}: error: {}",
                diagnostic.file, diagnostic.line, diagnostic.column, diagnostic.message
            )
        })
        .collect::<Vec<_>>();
    assert_ne!(
        status, 0,
        "kotlinc rejects the unresolved type\n{reference}"
    );
    assert_eq!(
        kotlinc,
        ["Broken.kt:2:16: error: unresolved reference 'Missing'."],
        "kotlinc diagnostics"
    );
    assert_eq!(
        common::source_set_compile::source_set_diagnostics(&sources, 0),
        kotlinc,
        "krusty diagnostics"
    );
}
