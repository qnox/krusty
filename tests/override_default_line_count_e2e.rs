//! An override that inherits a many-line default value from another file keeps its own file's line
//! count in the source map. The program is the shared regression, split into its two files.
use std::fs;

use super::common;

const PROGRAM: &str = include_str!("box_regressions/DefaultValueFromAnotherFileKeepsLineCount.kt");

/// The program's `// FILE:` sections as (name, text), in order.
fn files() -> Vec<(&'static str, &'static str)> {
    let mut files = Vec::new();
    let mut rest = PROGRAM;
    while let Some(start) = rest.find("// FILE: ") {
        let after = &rest[start + "// FILE: ".len()..];
        let (name, body) = after.split_once('\n').unwrap();
        let end = body.find("// FILE: ").unwrap_or(body.len());
        files.push((name.trim(), &body[..end]));
        rest = &body[end..];
    }
    files
}

#[test]
fn an_inherited_default_leaves_the_implementing_files_line_count() {
    let sources = files();
    assert_eq!(
        sources.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
        ["api.kt", "impl.kt"]
    );
    let _jh = common::java_home();
    let dir = std::env::temp_dir().join(format!("krusty_default_lines_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let reference_dir = dir.join("ref");
    fs::create_dir_all(&reference_dir).unwrap();
    let mut arguments = vec![
        "-d".to_string(),
        reference_dir.to_string_lossy().into_owned(),
    ];
    for (name, text) in &sources {
        let path = dir.join(name);
        fs::write(&path, text).unwrap();
        arguments.push(path.to_string_lossy().into_owned());
    }
    let Some((code, stderr)) = common::kotlinc_compile(&arguments) else {
        eprintln!("skip (reference toolchain unavailable)");
        return;
    };
    assert_eq!(code, 0, "kotlinc failed: {stderr}");
    let classpath = [common::stdlib_jar(), common::jdk_modules()];
    let classes = common::compile_in_process_files(&sources, &classpath, None)
        .expect("krusty failed to compile");
    let (_, bytes) = classes
        .iter()
        .find(|(emitted, _)| emitted == "Impl")
        .expect("krusty did not emit Impl");
    let reference = fs::read(reference_dir.join("Impl.class")).unwrap();
    fs::write(dir.join("ref.class"), &reference).unwrap();
    fs::write(dir.join("out.class"), bytes).unwrap();
    let expected = common::source_debug_extension(&dir.join("ref.class"));
    let actual = common::source_debug_extension(&dir.join("out.class"));
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(
        expected,
        [
            "SMAP",
            "impl.kt",
            "Kotlin",
            "*S Kotlin",
            "*F",
            "+ 1 impl.kt",
            "Impl",
            "+ 2 impl.kt",
            "ImplKt",
            "*L",
            "1#1,17:1",
            "1#2:18",
            "*S KotlinDebug",
            "*F",
            "+ 1 impl.kt",
            "Impl",
            "*L",
            "7#1:18",
            "*E",
        ],
        "kotlinc's map, spelled out so a change on either side is visible here"
    );
    assert_eq!(actual, expected, "Impl's SourceDebugExtension");
}
