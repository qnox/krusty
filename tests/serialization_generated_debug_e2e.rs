//! Exact debug-table ownership for serialization-generated members.

use krusty::kotlin_version::{environment_release, KotlinVersion, ReleaseRecords};

use super::common;
use super::common::compare_with_kotlinc_plugin;

const SERIALIZATION_VERSION: &str = "1.9.0";

const SOURCE: &str = "import kotlinx.serialization.Serializable\n\
                     \n\
                     @Serializable\n\
                     data class Spread(\n\
                     \x20   val first: Int,\n\
                     \x20   val second: String,\n\
                     \x20   val third: Boolean,\n\
                     )\n";

fn method_lines(text: &str, member: &str) -> Vec<String> {
    let lines = text.lines().map(str::trim).collect::<Vec<_>>();
    let method = lines
        .iter()
        .position(|line| line.contains(member) && line.ends_with(';'))
        .unwrap_or_else(|| panic!("missing method {member}:\n{text}"));
    lines
        .into_iter()
        .skip(method + 1)
        .skip_while(|line| !line.starts_with("LineNumberTable"))
        .skip(1)
        .take_while(|line| line.starts_with("line "))
        .map(str::to_string)
        .collect()
}

fn comparison(class: &str) -> super::common::ReferenceComparison {
    comparison_of("SerializeElementLines", SOURCE, class)
}

fn comparison_of(name: &str, source: &str, class: &str) -> super::common::ReferenceComparison {
    let plugin = common::kotlinc_lib_dir()
        .unwrap_or_else(|| panic!("reference compiler must be provisioned for this regression"))
        .join("kotlinx-serialization-compiler-plugin.jar");
    assert!(
        plugin.is_file(),
        "reference serialization plugin is missing at {}",
        plugin.display()
    );
    let runtime = krusty::toolchain::ensure_maven(
        "org.jetbrains.kotlinx",
        "kotlinx-serialization-core-jvm",
        SERIALIZATION_VERSION,
    )
    .unwrap_or_else(|| {
        panic!(
            "could not provision kotlinx-serialization-core-jvm:{SERIALIZATION_VERSION}; check \
             network access or set KRUSTY_DEPS_CACHE"
        )
    });
    let classpath = [runtime, common::stdlib_jar()];
    compare_with_kotlinc_plugin(
        name,
        source,
        class,
        &classpath,
        "25",
        &[format!("-Xplugin={}", plugin.display())],
    )
    .unwrap_or_else(|| panic!("reference kotlinc and javap must be available for this regression"))
}

/// `serialize` closes on the line the source declaration ends. Sibling generated members and the
/// source-class `write$Self` helper do not inherit that producer-owned fallthrough role.
#[test]
fn only_serialize_closes_on_the_declarations_end_line() {
    let serializer = comparison("Spread$$serializer");
    let serialize = method_lines(
        &serializer.reference,
        "void serialize(kotlinx.serialization.encoding.Encoder, Spread)",
    );
    assert_eq!(serialize, ["line 3: 12", "line 8: 40"]);
    assert_eq!(
        method_lines(
            &serializer.krusty,
            "void serialize(kotlinx.serialization.encoding.Encoder, Spread)",
        ),
        serialize
    );

    for member in [
        "Spread deserialize(kotlinx.serialization.encoding.Decoder)",
        "childSerializers()",
    ] {
        let expected = method_lines(&serializer.reference, member);
        assert!(
            !expected.is_empty(),
            "kotlinc omitted {member}'s line table"
        );
        assert!(
            expected.iter().all(|row| !row.starts_with("line 8:")),
            "{member} must not consume serialize's closing-line role: {expected:?}"
        );
        assert_eq!(
            method_lines(&serializer.krusty, member),
            expected,
            "{member}"
        );
    }

    let source_class = comparison("Spread");
    let expected = method_lines(&source_class.reference, "write$Self");
    assert!(
        !expected.is_empty(),
        "kotlinc omitted write$Self's line table"
    );
    assert!(
        expected.iter().all(|row| !row.starts_with("line 8:")),
        "write$Self must not consume serialize's closing-line role: {expected:?}"
    );
    assert_eq!(
        method_lines(&source_class.krusty, "write$Self"),
        expected,
        "write$Self"
    );
}

/// `write$Self` opens on the class's start line at its first instruction. A class whose element
/// serializers are cached starts with the cache read, and one whose first element has no default
/// starts with that element's unguarded write; neither may leave its first instructions without a
/// line.
#[test]
fn write_self_opens_on_the_class_line_at_its_first_instruction() {
    let source = "import kotlinx.serialization.Serializable\n\
                  \n\
                  @Serializable\n\
                  data class Cached(\n\
                  \x20   val names: List<String>,\n\
                  \x20   val count: Int = 1,\n\
                  )\n\
                  \n\
                  @Serializable\n\
                  data class Leading(\n\
                  \x20   val name: String,\n\
                  \x20   val count: Int = 1,\n\
                  )\n";
    let expected_tables = ReleaseRecords::new(&[
        (
            KotlinVersion::V2_4_21,
            [
                ("Cached", ["line 3: 0", "line 6: 46", "line 3: 47"]),
                ("Leading", ["line 9: 0", "line 12: 31", "line 9: 32"]),
            ],
        ),
        (
            KotlinVersion::V2_5_0,
            [
                ("Cached", ["line 3: 0", "line 6: 42", "line 3: 43"]),
                ("Leading", ["line 9: 0", "line 12: 27", "line 9: 28"]),
            ],
        ),
    ])
    .get(environment_release())
    .expect("the selected Kotlin release has recorded serialization line tables");
    for &(class, expected) in expected_tables {
        let compared = comparison_of("WriteSelfOpeningLine", source, class);
        let reference = method_lines(&compared.reference, "write$Self");
        assert_eq!(reference, expected, "kotlinc's {class}.write$Self");
        assert_eq!(
            method_lines(&compared.krusty, "write$Self"),
            reference,
            "{class}.write$Self"
        );
        assert_eq!(compared.krusty_bytes, compared.reference_bytes, "{class}");
    }
}
