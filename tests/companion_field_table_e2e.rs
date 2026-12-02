//! The order of a class's field table around its `companion object`, against kotlinc's own build of
//! the same program under each release: before 2.5 the `Companion` field leads and the companion's
//! statics follow the instance fields; from 2.5 every field stands in program order.

use crate::common;
use krusty::kotlin_version::KotlinVersion;

const SOURCE: &str = include_str!("box_regressions/companionFieldAmongProperties.kt");

/// The field names of each class in `files`, in class-file order.
fn field_tables(files: &[(String, Vec<u8>)]) -> Vec<(String, Vec<String>)> {
    let mut tables: Vec<_> = files
        .iter()
        .filter(|(_, bytes)| bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]))
        .map(|(name, bytes)| {
            let info = krusty::jvm::classreader::parse_class(bytes).expect("a readable class");
            (
                name.trim_end_matches(".class").to_string(),
                info.fields
                    .iter()
                    .map(|field| field.name.to_string())
                    .collect(),
            )
        })
        .collect();
    tables.sort();
    tables
}

fn krusty_tables(release: KotlinVersion) -> Vec<(String, Vec<String>)> {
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
    field_tables(&files)
}

fn kotlinc_tables(release: KotlinVersion) -> Vec<(String, Vec<String>)> {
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
        if !path.is_file() {
            continue;
        }
        let name = path
            .file_name()
            .expect("file name")
            .to_string_lossy()
            .into_owned();
        files.push((name, std::fs::read(&path).expect("read class")));
    }
    let _ = std::fs::remove_dir_all(work);
    field_tables(&files)
}

#[test]
fn the_field_table_leads_with_the_companion_before_2_5() {
    let release = KotlinVersion::V2_4_21;
    assert_eq!(krusty_tables(release), kotlinc_tables(release));
}

#[test]
fn the_field_table_is_in_program_order_from_2_5() {
    let release = KotlinVersion::V2_5_0_RC2;
    let tables = krusty_tables(release);
    assert_eq!(tables, kotlinc_tables(release));
    let middle = tables
        .iter()
        .find(|(name, _)| name == "Middle")
        .expect("Middle");
    assert_eq!(
        middle.1,
        [
            "first",
            "second",
            "third",
            "Companion",
            "shared",
            "CONSTANT",
            "counter",
            "last"
        ],
    );
}
