//! Full-class byte identity for `@kotlin.annotation.Target` Java mirrors under JDK 8+,
//! pre-JDK-8 classpaths, and `-Xno-new-java-annotation-targets`.

use std::path::Path;

use super::common;

const SOURCE: &str = r#"
@Target(AnnotationTarget.TYPE)
annotation class TypeOnly

@Target(AnnotationTarget.TYPE_PARAMETER)
annotation class TypeParamOnly

@Target(
    AnnotationTarget.TYPE,
    AnnotationTarget.TYPE_PARAMETER,
    AnnotationTarget.CLASS,
    AnnotationTarget.FUNCTION
)
annotation class Mixed

@Target(AnnotationTarget.PROPERTY)
annotation class KotlinOnly

annotation class Absent

@Target(AnnotationTarget.TYPE)
@Retention(AnnotationRetention.RUNTIME)
annotation class Recursive(vararg val arg: @Recursive("a") String = [])
"#;

fn collect_classes(root: &Path, dir: &Path, classes: &mut Vec<(String, Vec<u8>)>) {
    for entry in std::fs::read_dir(dir).expect("read compiler output") {
        let path = entry.expect("read compiler output entry").path();
        if path.is_dir() {
            collect_classes(root, &path, classes);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("class") {
            let name = path
                .strip_prefix(root)
                .expect("class below output root")
                .with_extension("")
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            classes.push((name, std::fs::read(path).expect("read emitted class")));
        }
    }
}

fn compile_krusty(args: &[String]) -> Vec<(String, Vec<u8>)> {
    let work = common::scratch_dir().expect("allocate krusty annotation fixture");
    let source = work.join("Targets.kt");
    let output = work.join("out");
    std::fs::create_dir_all(&output).expect("create krusty output");
    std::fs::write(&source, SOURCE).expect("write krusty annotation fixture");
    let mut command = std::process::Command::new(common::krusty_binary());
    command.args(["-d", output.to_str().expect("UTF-8 output")]);
    command.args(args);
    let result = command.arg(&source).output().expect("run krusty CLI");
    assert!(
        result.status.success(),
        "krusty failed under {args:?}: stdout={} stderr={}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let mut classes = Vec::new();
    collect_classes(&output, &output, &mut classes);
    classes.sort_by(|left, right| left.0.cmp(&right.0));
    assert!(!classes.is_empty(), "krusty emitted no classes");
    let _ = std::fs::remove_dir_all(work);
    classes
}

fn compile_kotlinc(args: &[String]) -> Option<Vec<(String, Vec<u8>)>> {
    let work = common::scratch_dir()?;
    let source = work.join("Targets.kt");
    let output = work.join("out");
    std::fs::create_dir_all(&output).ok()?;
    std::fs::write(&source, SOURCE).ok()?;
    let mut full_args = vec![
        "-d".to_string(),
        output.to_string_lossy().into_owned(),
        "-nowarn".to_string(),
    ];
    full_args.extend(args.iter().cloned());
    full_args.push(source.to_string_lossy().into_owned());
    let (code, stderr) = common::kotlinc_compile(&full_args)?;
    assert_eq!(code, 0, "kotlinc failed under {args:?}: {stderr}");
    let mut classes = Vec::new();
    collect_classes(&output, &output, &mut classes);
    classes.sort_by(|left, right| left.0.cmp(&right.0));
    assert!(!classes.is_empty(), "kotlinc emitted no classes");
    let _ = std::fs::remove_dir_all(work);
    Some(classes)
}

fn assert_matches_kotlinc(args: &[String]) {
    let Some(reference) = compile_kotlinc(args) else {
        eprintln!("skip (kotlinc unavailable for {args:?})");
        return;
    };
    let krusty = compile_krusty(args);
    let krusty_names: Vec<&str> = krusty.iter().map(|(name, _)| name.as_str()).collect();
    let reference_names: Vec<&str> = reference.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(krusty_names, reference_names, "class sets under {args:?}");
    for ((name, ours), (_, theirs)) in krusty.iter().zip(&reference) {
        if ours != theirs {
            let work = common::scratch_dir().expect("allocate diff dir");
            let ours_path = work.join("krusty.class");
            let theirs_path = work.join("kotlinc.class");
            std::fs::write(&ours_path, ours).expect("write krusty class");
            std::fs::write(&theirs_path, theirs).expect("write kotlinc class");
            let javap_ours =
                common::javap(&["-v", "-p", &ours_path.to_string_lossy()]).unwrap_or_default();
            let javap_theirs =
                common::javap(&["-v", "-p", &theirs_path.to_string_lossy()]).unwrap_or_default();
            let _ = std::fs::remove_dir_all(work);
            panic!(
                "{name} differs from kotlinc under {args:?}\n--- krusty ---\n{javap_ours}\n--- kotlinc ---\n{javap_theirs}"
            );
        }
    }
}

#[test]
fn jdk8_plus_default_matches_kotlinc_with_java8_targets() {
    assert_matches_kotlinc(&[]);
}

#[test]
fn flag_no_new_java_annotation_targets_matches_kotlinc() {
    assert_matches_kotlinc(&["-Xno-new-java-annotation-targets".to_string()]);
}

#[test]
fn pre_jdk8_mock_classpath_omits_java8_targets_like_kotlinc() {
    let Some(box_dir) = krusty::toolchain::box_corpus_dir() else {
        eprintln!("skip (provisioned box corpus unavailable)");
        return;
    };
    let mock_rt = krusty::toolchain::box_mock_jdk_rt_jar(&box_dir)
        .unwrap_or_else(|error| panic!("mock JDK unavailable for {box_dir:?}: {error}"));
    assert_matches_kotlinc(&[
        "-no-jdk".to_string(),
        "-classpath".to_string(),
        mock_rt.to_string_lossy().into_owned(),
    ]);
}
