//! A constant `Char.code` in the line table, against kotlinc's own build of the same program under
//! each release: before 2.5 the IR folds it to its value; from 2.5 the inline getter runs and
//! marks the caller's line again after it.

use crate::common;
use krusty::kotlin_version::KotlinVersion;

const SOURCE: &str = "\
class Holder(val value: Int)

fun consume(value: Int) = value

fun box(): String {
    val a = consume('a'.code)
    val b = Holder('b'.code + 1).value
    val c = consume(
        Char.MAX_VALUE.code,
    )
    consume(a + b + c)
    return \"OK\"
}
";

/// The `LineNumberTable` rows (`class line: pc`) of every method.
fn line_rows(files: &[(String, Vec<u8>)]) -> Vec<String> {
    let mut rows = Vec::new();
    for (name, bytes) in files {
        if !bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]) {
            continue;
        }
        let dir = common::scratch_dir().expect("scratch directory");
        let class_file = dir.join("Under.class");
        std::fs::write(&class_file, bytes).expect("write class");
        let listing = common::javap(&["-c", "-l", "-p", &class_file.to_string_lossy()])
            .expect("pooled javap is available");
        let before = rows.len();
        for line in listing.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("line ") {
                rows.push(format!("{} {trimmed}", name.trim_end_matches(".class")));
            }
        }
        assert!(
            rows.len() > before,
            "javap listed no line table for {name}:\n{listing}"
        );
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
    line_rows(&files)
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
    line_rows(&files)
}

#[test]
fn a_constant_char_code_is_folded_before_2_5() {
    let release = KotlinVersion::V2_4_21;
    assert_eq!(krusty_rows(release), kotlinc_rows(release));
}

#[test]
fn a_constant_char_code_runs_its_inline_getter_from_2_5() {
    let release = KotlinVersion::V2_5_0;
    let rows = krusty_rows(release);
    assert_eq!(rows, kotlinc_rows(release));
    assert!(
        rows.len() > krusty_rows(KotlinVersion::V2_4_21).len(),
        "{rows:?}"
    );
}
