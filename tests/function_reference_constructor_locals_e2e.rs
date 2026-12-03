//! The constructor-parameter names in a function reference carrier's `LocalVariableTable`, against
//! kotlinc's own build of the same program under each release: a bound receiver is `receiver0`
//! before 2.5 and `receiver` from it, and the context arguments a contextual reference binds
//! (a 2.5 feature) are `contextArguments`.

use crate::common;
use krusty::kotlin_version::KotlinVersion;

const BOUND: &str = "\
class Holder(val tag: Int) {
    fun member(value: Int) = tag + value
}

fun apply(block: (Int) -> Any) = block(1)

fun box(): String {
    apply(Holder(1)::member)
    return \"OK\"
}
";

const CONTEXTUAL: &str = "\
// LANGUAGE: +ContextParameters +CallableReferencesToContextual
class Box(val text: String)
context(box: Box) fun top(value: Int) = box.text + value

fun apply(block: (Int) -> Any) = block(1)

fun box(): String {
    with(Box(\"a\")) {
        apply(::top)
    }
    return \"OK\"
}
";

/// The `LocalVariableTable` rows (`class slot name descriptor`) of every reference carrier's
/// constructor.
fn constructor_local_rows(files: &[(String, Vec<u8>)]) -> Vec<String> {
    let mut rows = Vec::new();
    for (name, bytes) in files {
        let class = name.trim_end_matches(".class");
        if !bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]) || !class.contains("$box$") {
            continue;
        }
        let dir = common::scratch_dir().expect("scratch directory");
        let class_file = dir.join("Under.class");
        std::fs::write(&class_file, bytes).expect("write class");
        let listing = common::javap(&["-l", "-p", &class_file.to_string_lossy()])
            .expect("pooled javap is available");
        let mut in_constructor = false;
        for line in listing.lines() {
            let trimmed = line.trim();
            if line.starts_with("  ") && !line.starts_with("   ") && trimmed.ends_with(';') {
                in_constructor =
                    trimmed.starts_with(class) && trimmed[class.len()..].starts_with('(');
            }
            let fields: Vec<_> = trimmed.split_whitespace().collect();
            if in_constructor
                && fields.len() == 5
                && fields[0].parse::<u32>().is_ok()
                && fields[3] != "this"
            {
                rows.push(format!("{class} {} {} {}", fields[2], fields[3], fields[4]));
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }
    rows.sort();
    rows
}

fn krusty_rows(release: KotlinVersion, source: &str) -> Vec<String> {
    let language = krusty::language_version::LanguageVersion::default_for(release);
    let settings =
        krusty::language_settings::LanguageSettings::for_release(release, language, None, &[])
            .expect("release settings");
    let files = common::source_set_compile::compile(
        &[("Main.kt", source)],
        &[common::stdlib_jar()],
        Some(common::jdk_modules().as_path()),
        None,
        None,
        &settings,
    )
    .expect("krusty compiles the program");
    constructor_local_rows(&files)
}

fn kotlinc_rows(release: KotlinVersion, source: &str) -> Vec<String> {
    let release = release.to_string();
    let work = common::scratch_dir().expect("scratch directory");
    let main = work.join("Main.kt");
    std::fs::write(&main, source).expect("write the program");
    let output = work.join("out");
    let args = vec![
        main.to_string_lossy().into_owned(),
        "-d".to_string(),
        output.to_string_lossy().into_owned(),
        "-cp".to_string(),
        common::stdlib_jar().to_string_lossy().into_owned(),
        "-Xcontext-parameters".to_string(),
        "-Xcallable-references-to-contextual".to_string(),
    ];
    let (code, diagnostics) = common::kotlinc_server::kotlinc_compile_for_release(&release, &args)
        .unwrap_or_else(|| panic!("kotlinc {release} is unavailable"));
    assert_eq!(
        code, 0,
        "kotlinc {release} rejected the program: {diagnostics}"
    );
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&output).expect("kotlinc output") {
        let path = entry.expect("entry").path();
        if path.is_file() {
            let name = path.file_name().expect("file name").to_string_lossy();
            files.push((name.into_owned(), std::fs::read(&path).expect("read class")));
        }
    }
    let _ = std::fs::remove_dir_all(work);
    constructor_local_rows(&files)
}

#[test]
fn a_bound_receiver_is_numbered_before_2_5() {
    let release = KotlinVersion::V2_4_21;
    let rows = krusty_rows(release, BOUND);
    assert_eq!(rows, kotlinc_rows(release, BOUND));
    assert!(
        rows.iter().any(|row| row.contains(" receiver0 ")),
        "{rows:?}"
    );
}

#[test]
fn a_bound_receiver_is_plain_from_2_5() {
    let release = KotlinVersion::V2_5_0;
    let rows = krusty_rows(release, BOUND);
    assert_eq!(rows, kotlinc_rows(release, BOUND));
    assert!(
        rows.iter().any(|row| row.contains(" receiver ")),
        "{rows:?}"
    );
}

#[test]
fn the_context_arguments_of_a_contextual_reference_are_named_plainly() {
    let release = KotlinVersion::V2_5_0;
    let rows = krusty_rows(release, CONTEXTUAL);
    assert_eq!(rows, kotlinc_rows(release, CONTEXTUAL));
    assert!(
        rows.iter().any(|row| row.contains(" contextArguments ")),
        "{rows:?}"
    );
}
