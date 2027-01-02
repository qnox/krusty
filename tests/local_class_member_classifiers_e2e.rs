//! The classifiers a local class declares as members: the classes their bodies declare are named
//! under them, and a `companion object` among them is rejected as kotlinc rejects it.

use super::common;

// PLATFORM-SPECIFIC: compare every JVM class of the shared program with kotlinc's.
#[test]
fn classes_declared_inside_a_local_classs_member_classes_are_kotlincs() {
    let source = include_str!("box_regressions/LocalClassMemberClassifiers.kt");
    for class in [
        "LocalClassMemberClassifiersKt",
        "LocalClassMemberClassifiersKt$box$Outer",
        "LocalClassMemberClassifiersKt$box$Outer$Inner",
        "LocalClassMemberClassifiersKt$box$Outer$Inner$held$1",
        "LocalClassMemberClassifiersKt$box$Outer$Inner$Deeper",
        "LocalClassMemberClassifiersKt$box$Outer$Inner$Deeper$value$Local",
        "LocalClassMemberClassifiersKt$box$Outer$Inner$Deeper$value$Local$value$1",
        "LocalClassMemberClassifiersKt$box$Outer$anonymous$wrapper$1",
        "LocalClassMemberClassifiersKt$box$Outer$anonymous$wrapper$1$Member",
        "LocalClassMemberClassifiersKt$box$Outer$anonymous$wrapper$1$Member$value$1",
    ] {
        common::assert_class_matches_kotlinc("LocalClassMemberClassifiers", source, class);
    }
    common::expect_box_same_as_kotlinc(source, "LocalClassMemberClassifiersRun");
}

// PLATFORM-SPECIFIC: compare every JVM class of the minimal local inner class case with kotlinc's.
#[test]
fn anonymous_object_in_local_inner_class_method_is_kotlincs() {
    let source =
        "fun g(): Any { class A { inner class B { fun c() = object {} } }; return A().B().c() }\n";
    for class in [
        "LocalInnerAnonymousKt",
        "LocalInnerAnonymousKt$g$A",
        "LocalInnerAnonymousKt$g$A$B",
        "LocalInnerAnonymousKt$g$A$B$c$1",
    ] {
        common::assert_class_matches_kotlinc("LocalInnerAnonymous", source, class);
    }
}

/// The classes the krusty executable writes for `source`, with no compiler plugin, as the
/// reference compiler runs. The in-process module helper switches every built-in plugin on, and
/// under one krusty keeps the unread capture fields of a class in an `inner` class.
fn classes_of_a_compile_without_plugins(
    stem: &str,
    source: &str,
) -> std::collections::BTreeMap<String, Vec<u8>> {
    let work = std::env::temp_dir().join(format!("krusty-{stem}-{}", std::process::id()));
    let output = work.join("out");
    std::fs::create_dir_all(&output).expect("scratch directory");
    let path = work.join(format!("{stem}.kt"));
    std::fs::write(&path, source).expect("write source");
    let result = std::process::Command::new(common::krusty_binary())
        .args(["-no-stdlib", "-classpath"])
        .arg(common::stdlib_jar())
        .arg("-d")
        .arg(&output)
        .arg(&path)
        .output()
        .expect("run krusty");
    assert!(
        result.status.success(),
        "krusty failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let classes = std::fs::read_dir(&output)
        .expect("output directory")
        .map(|entry| entry.expect("output entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "class")
        })
        .map(|path| {
            let name = path.file_stem().expect("class name").to_string_lossy();
            (name.into_owned(), std::fs::read(&path).expect("class file"))
        })
        .collect();
    std::fs::remove_dir_all(work).expect("remove scratch directory");
    classes
}

// PLATFORM-SPECIFIC: every JVM class of each shared program is kotlinc's, whole.
#[test]
fn suspend_lambdas_and_generic_member_classes_are_kotlincs() {
    for (stem, source) in [
        (
            "LocalClassMemberSuspendLambdas",
            include_str!("box_regressions/LocalClassMemberSuspendLambdas.kt"),
        ),
        (
            "LocalClassGenericMemberClasses",
            include_str!("box_regressions/LocalClassGenericMemberClasses.kt"),
        ),
    ] {
        let file = format!("{stem}.kt");
        let reference = common::classes_against_kotlinc_module(&[(&file, source)]).reference;
        let krusty = classes_of_a_compile_without_plugins(stem, source);
        assert_eq!(
            krusty.keys().collect::<Vec<_>>(),
            reference.keys().collect::<Vec<_>>()
        );
        for (name, reference) in &reference {
            assert_eq!(&krusty[name], reference, "{name} differs from kotlinc's");
        }
        common::expect_box_same_as_kotlinc(source, &format!("{stem}Run"));
    }
}

#[test]
fn a_companion_object_in_a_local_class_is_rejected_for_its_modifier_alone() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "Companions.kt",
        r#"fun bare(): Any {
    class A { companion object }
    return A()
}
fun named(): Any {
    class B {
        companion object Named {
            fun value() = object {}
        }
    }
    return B.value()
}
"#,
    )]);
}
