//! An override's `T & Any` parameter is a different type from `T`. kotlinc reports that a
//! member taking `T` overrides nothing and leaves the `T & Any` member unimplemented, for a
//! class's type parameter and for a function's own. The accepted overrides are the shared
//! `definitelyNonNullOverride.kt` box regression.

use super::common;

const SOURCES: [(&str, &str); 2] = [
    (
        "Bases.kt",
        include_str!("fixtures/definitely_non_null_overrides/Bases.kt"),
    ),
    (
        "Overrides.kt",
        include_str!("fixtures/definitely_non_null_overrides/Overrides.kt"),
    ),
];

#[test]
fn an_override_taking_the_parameter_does_not_implement_its_definitely_non_null_face() {
    let work = common::scratch_dir().expect("allocate override fixture");
    let sources = SOURCES
        .iter()
        .map(|(name, text)| {
            let path = work.join(name);
            std::fs::write(&path, text).expect("write override fixture");
            path.to_str().expect("UTF-8 source path").to_owned()
        })
        .collect::<Vec<_>>();
    let reference = work.join("reference");
    let krusty = work.join("krusty");
    let mut args = vec![
        "-d".to_owned(),
        reference
            .to_str()
            .expect("UTF-8 reference output path")
            .to_owned(),
    ];
    args.extend(sources);
    let (exit, stderr) = common::kotlinc_compile(&args).expect("reference compiler available");
    assert_ne!(exit, 0, "{stderr}");
    args[1] = krusty
        .to_str()
        .expect("UTF-8 krusty output path")
        .to_owned();
    let output = std::process::Command::new(common::krusty_binary())
        .args(&args)
        .output()
        .expect("run krusty CLI");
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    common::assert_same_cli_diagnostic_stream(&output, exit, &stderr, &work, &args);
    let _ = std::fs::remove_dir_all(work);
}
