//! An unsigned `a..b` in the line table, against kotlinc's own build of the same program under
//! each release: the constructor call copied from the inline `rangeTo` declaration carries no
//! offsets, so its line starts at the first constant operand rather than at the `new`, and at the
//! `new` only when no operand marks it.

use crate::common;
use krusty::kotlin_version::KotlinVersion;
use std::path::Path;

const SOURCE: &str = "\
fun box(a: UInt, b: UInt, values: Array<UInt>, index: Int): String {
    val ints = 3u..5u
    val longs = 3uL..5uL
    val ordinary = 3..5
    val locals = a..b
    val leading = a..5u
    val trailing = 3u..b
    val compoundStart = values.get(
        index
    )..b
    val compoundEnd = a..values.get(
        index
    )
    a..b
    3u..b
    return if (ints.first == 3u && longs.last == 5uL && ordinary.last == 5) \"OK\" else \"FAIL\"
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

fn krusty_rows(release: KotlinVersion, stdlib: &Path) -> Vec<String> {
    let language = krusty::language_version::LanguageVersion::default_for(release);
    let settings =
        krusty::language_settings::LanguageSettings::for_release(release, language, None, &[])
            .expect("release settings");
    let files = common::source_set_compile::compile(
        &[("Main.kt", SOURCE)],
        &[stdlib.to_path_buf()],
        Some(common::jdk_modules().as_path()),
        None,
        None,
        &settings,
    )
    .expect("krusty compiles the program");
    line_rows(&files)
}

fn kotlinc_rows(release: KotlinVersion, stdlib: &Path) -> Vec<String> {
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
        stdlib.to_string_lossy().into_owned(),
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

fn check_range_lines(release: KotlinVersion) {
    let stdlib = common::kotlinc_server::kotlinc_lib_for_release(&release.to_string())
        .expect("pinned Kotlin distribution")
        .join("kotlin-stdlib.jar");
    assert_eq!(
        krusty_rows(release, &stdlib),
        kotlinc_rows(release, &stdlib)
    );
}

#[test]
fn an_unsigned_range_starts_its_line_at_its_first_operand_in_2_4() {
    check_range_lines(KotlinVersion::V2_4_21);
}

#[test]
fn an_unsigned_range_starts_its_line_at_its_first_operand_in_2_5() {
    check_range_lines(KotlinVersion::V2_5_0);
}
