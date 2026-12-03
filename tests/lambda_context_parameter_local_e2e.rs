//! A lambda literal's context parameter in its implementation method's `LocalVariableTable`,
//! against kotlinc's own build of the same program under each release: before 2.5 the slot is
//! unnamed; from 2.5 it is named `$context-<Type>`.

use crate::common;
use krusty::kotlin_version::KotlinVersion;

const SOURCE: &str = "\
// LANGUAGE: +ContextParameters
class Box { fun text() = \"ok\" }

context(box: Box)
fun read(): String = box.text()

fun withBox(block: context(Box) () -> String): String = block(Box())
fun withBoxAndInt(block: context(Box) (Int) -> String): String = block(Box(), 1)

fun box(): String {
    val first = withBox { read() }
    val second = withBoxAndInt { index -> read() + index }
    val bound: context(Box) () -> String = { read() }
    return first + second + withBox(bound)
}
";

/// The `LocalVariableTable` rows (`slot name descriptor`) of every lambda implementation method.
fn lambda_local_rows(files: &[(String, Vec<u8>)]) -> Vec<String> {
    let mut rows = Vec::new();
    for (name, bytes) in files {
        if !bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]) {
            continue;
        }
        let dir = common::scratch_dir().expect("scratch directory");
        let class_file = dir.join("Under.class");
        std::fs::write(&class_file, bytes).expect("write class");
        let listing = common::javap(&["-l", "-p", &class_file.to_string_lossy()])
            .expect("pooled javap is available");
        let mut in_lambda = false;
        for line in listing.lines() {
            let trimmed = line.trim();
            if line.starts_with("  ") && !line.starts_with("   ") && trimmed.ends_with(';') {
                in_lambda = trimmed.contains("$lambda$");
            }
            let fields: Vec<_> = trimmed.split_whitespace().collect();
            if in_lambda && fields.len() == 5 && fields[0].parse::<u32>().is_ok() {
                rows.push(format!(
                    "{} {} {} {}",
                    name.trim_end_matches(".class"),
                    fields[2],
                    fields[3],
                    fields[4]
                ));
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }
    rows.sort();
    rows
}

fn krusty_rows(release: KotlinVersion) -> Vec<String> {
    let language = krusty::language_version::LanguageVersion::default_for(release);
    let settings =
        krusty::language_settings::LanguageSettings::for_release(release, language, None, &[])
            .expect("release settings");
    let files = common::source_set_compile::compile(
        &[("Main.kt", SOURCE)],
        &[common::stdlib_jar()],
        Some(common::jdk_modules().as_path()),
        None,
        None,
        &settings,
    )
    .expect("krusty compiles the program");
    lambda_local_rows(&files)
}

fn kotlinc_rows(release: KotlinVersion) -> Vec<String> {
    let release = release.to_string();
    let work = common::scratch_dir().expect("scratch directory");
    let main = work.join("Main.kt");
    std::fs::write(&main, SOURCE).expect("write the program");
    let output = work.join("out");
    let args = vec![
        main.to_string_lossy().into_owned(),
        "-d".to_string(),
        output.to_string_lossy().into_owned(),
        "-cp".to_string(),
        common::stdlib_jar().to_string_lossy().into_owned(),
        "-Xcontext-parameters".to_string(),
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
    lambda_local_rows(&files)
}

#[test]
fn a_lambda_literals_context_parameter_is_unnamed_before_2_5() {
    let release = KotlinVersion::V2_4_21;
    let rows = krusty_rows(release);
    assert_eq!(rows, kotlinc_rows(release));
    assert!(
        rows.iter().all(|row| !row.contains("$context-")),
        "{rows:?}"
    );
}

#[test]
fn a_lambda_literals_context_parameter_is_named_from_2_5() {
    let release = KotlinVersion::V2_5_0;
    let rows = krusty_rows(release);
    assert_eq!(rows, kotlinc_rows(release));
    assert_eq!(
        rows.iter()
            .filter(|row| row.contains(" $context-Box "))
            .count(),
        3,
        "{rows:?}"
    );
}
