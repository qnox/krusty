//! Overrides of `MutableCollection.remove` with an `int`-carried parameter (`Int`, `UInt`,
//! value classes whose recursive carrier is `Int`) box parameter 0 (`Integer`, `UInt`, `Z`) to
//! avoid colliding with `java.util.List.remove(int)`, mark it `@Nullable` without a null check,
//! and unsigned collection barriers test their boxed wrapper class.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/mutableCollectionIntRemoveBoxing.kt");

#[test]
fn mutable_collection_int_remove_boxing_matches_kotlinc_bytes() {
    let prepared = common::portable_sources::for_jvm(PROGRAM);
    let classes = common::classes_against_kotlinc_module(&[(
        "mutableCollectionIntRemoveBoxing.kt",
        &prepared,
    )]);
    assert_eq!(
        classes.krusty.keys().collect::<Vec<_>>(),
        classes.reference.keys().collect::<Vec<_>>(),
        "complete class inventory"
    );
    let differences = classes
        .reference
        .iter()
        .filter_map(|(name, reference)| {
            let ours = &classes.krusty[name];
            (reference != ours).then(|| common::exact_class_difference(name, reference, ours))
        })
        .collect::<Vec<_>>();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn mutable_collection_int_remove_boxing_runs_like_kotlinc() {
    let prepared = common::portable_sources::for_jvm(PROGRAM);
    common::expect_box_same_as_kotlinc(&prepared, "MutableCollectionIntRemoveBoxing");
}

#[test]
fn mutable_collection_int_remove_boxing_disabled_jvm_default_matches_kotlinc() {
    fn collect_classes(
        root: &std::path::Path,
        dir: &std::path::Path,
        out: &mut std::collections::BTreeMap<String, Vec<u8>>,
    ) {
        for entry in std::fs::read_dir(dir).expect("read class output directory") {
            let path = entry.expect("read class entry").path();
            if path.is_dir() {
                collect_classes(root, &path, out);
            } else if path.extension().and_then(|ext| ext.to_str()) == Some("class") {
                let name = path
                    .strip_prefix(root)
                    .expect("class under root")
                    .with_extension("")
                    .to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "/");
                out.insert(name, std::fs::read(path).expect("read class bytes"));
            }
        }
    }

    let prepared = common::portable_sources::for_jvm(PROGRAM);
    let work = common::scratch_dir().expect("allocate disable-mode scratch");
    let source = work.join("mutableCollectionIntRemoveBoxing.kt");
    std::fs::write(&source, &prepared).expect("write fixture source");
    let krusty_out = work.join("krusty");
    let ref_out = work.join("ref");
    std::fs::create_dir_all(&krusty_out).expect("create krusty output");
    std::fs::create_dir_all(&ref_out).expect("create reference output");
    let krusty_res = std::process::Command::new(common::krusty_binary())
        .args([
            "-d",
            krusty_out.to_str().expect("UTF-8 output"),
            "-jvm-default=disable",
            source.to_str().expect("UTF-8 source"),
        ])
        .output()
        .expect("run krusty");
    assert!(
        krusty_res.status.success(),
        "krusty failed under -jvm-default=disable: {}",
        String::from_utf8_lossy(&krusty_res.stderr)
    );
    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        ref_out.to_string_lossy().into_owned(),
        "-nowarn".to_string(),
        "-jvm-default=disable".to_string(),
        source.to_string_lossy().into_owned(),
    ])
    .expect("reference kotlinc unavailable");
    assert_eq!(
        code, 0,
        "kotlinc failed under -jvm-default=disable: {stderr}"
    );

    let mut ours = std::collections::BTreeMap::new();
    let mut reference = std::collections::BTreeMap::new();
    collect_classes(&krusty_out, &krusty_out, &mut ours);
    collect_classes(&ref_out, &ref_out, &mut reference);
    let _ = std::fs::remove_dir_all(&work);

    assert_eq!(
        ours.keys().collect::<Vec<_>>(),
        reference.keys().collect::<Vec<_>>(),
        "complete class inventory under -jvm-default=disable"
    );
    let differences = reference
        .iter()
        .filter_map(|(name, expected)| {
            let actual = &ours[name];
            (expected != actual).then(|| common::exact_class_difference(name, expected, actual))
        })
        .collect::<Vec<_>>();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));

    let class_vec: Vec<(String, Vec<u8>)> = ours.into_iter().collect();
    let box_class = common::find_box_class(&class_vec).expect("box() class");
    assert_eq!(
        common::run_box(&class_vec, &box_class, &[common::stdlib_jar()]).as_deref(),
        Some("OK")
    );
}
