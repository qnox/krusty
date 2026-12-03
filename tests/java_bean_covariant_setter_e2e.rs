//! A Java bean setter pairs with its getter when a use-site `out` projection sits on a
//! covariant type parameter. `List<String>` and `List<? extends String>` are one `var`, which
//! is how `com.sun.jdi.ArrayReference.values` is assigned. An invariant parameter, a wider
//! bound, and a `? super` wildcard stay a `val`.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/javaBeanCovariantSetter.kt");

const BOUNDS_JAVA: &str = "import java.util.List;\n\
import java.util.Map;\n\
\n\
public class Bounds<E> {\n\
    public List<String> getValues() { return null; }\n\
    public void setValues(List<? extends String> values) {}\n\
\n\
    public List<? extends String> getProjected() { return null; }\n\
    public void setProjected(List<String> projected) {}\n\
\n\
    public Map<String, String> getEntryValue() { return null; }\n\
    public void setEntryValue(Map<String, ? extends String> entryValue) {}\n\
\n\
    public Map.Entry<String, String> getEntry() { return null; }\n\
    public void setEntry(Map.Entry<? extends String, String> entry) {}\n\
\n\
    public List<E> getFormal() { return null; }\n\
    public void setFormal(List<? extends E> formal) {}\n\
\n\
    public List<String> getWider() { return null; }\n\
    public void setWider(List<? extends CharSequence> wider) {}\n\
\n\
    public Map<String, String> getKey() { return null; }\n\
    public void setKey(Map<? extends String, String> key) {}\n\
\n\
    public Holder<String> getHolder() { return null; }\n\
    public void setHolder(Holder<? extends String> holder) {}\n\
\n\
    public List<String> getLower() { return null; }\n\
    public void setLower(List<? super String> lower) {}\n\
}\n\
\n\
class Holder<T> {}\n";

const BOUNDS_KT: &str = r#"fun use(b: Bounds<String>, values: List<String>, entry: Map.Entry<String, String>) {
    b.values = values
    b.projected = values
    b.entryValue = mapOf("a" to "b")
    b.entry = entry
    b.formal = values
    b.wider = values
    b.key = mapOf("a" to "b")
    b.holder = Holder()
    b.lower = values
}
"#;

fn located(line: usize, column: usize, message: &str) -> common::CompilerError {
    common::CompilerError {
        file: "Bounds.kt".to_string(),
        line,
        column,
        message: message.to_string(),
    }
}

fn classpath(java: &[(&str, &str)]) -> Vec<std::path::PathBuf> {
    let sources = java
        .iter()
        .map(|(name, source)| ((*name).to_string(), (*source).to_string()))
        .collect::<Vec<_>>();
    let (classes, _) = common::javac_compile(&sources, &[]).expect("javac must compile the bean");
    vec![classes, common::stdlib_jar()]
}

/// Every error, in emission order, from stderr. Stdout must not carry errors.
fn errors(result: &common::CompilerDiagnosticResult) -> Vec<common::CompilerError> {
    let stdout = common::compiler_errors(&result.krusty_stdout);
    assert_eq!(stdout, [], "krusty emitted errors on stdout");
    common::compiler_errors(&result.krusty_stderr)
}

#[test]
fn a_covariant_java_bean_setter_assigns_like_kotlinc() {
    let (kotlin, java) = krusty::conformance::split_files(PROGRAM).expect("box file splits");
    let java = java
        .iter()
        .map(|(name, source)| (name.as_str(), source.as_str()))
        .collect::<Vec<_>>();
    let classpath = classpath(&java);
    let kotlin_files = kotlin
        .iter()
        .map(|(name, source)| (format!("{name}.kt"), source.as_str()))
        .collect::<Vec<_>>();
    let kotlin_refs = kotlin_files
        .iter()
        .map(|(name, source)| (name.as_str(), *source))
        .collect::<Vec<_>>();
    let result = common::compiler_diagnostics(&kotlin_refs, &classpath);
    let reference = common::compiler_errors(&result.reference_stderr);
    assert_eq!(
        result.reference_code, 0,
        "kotlinc rejected the bean assignment: {}",
        result.reference_stderr
    );
    assert_eq!(
        (reference.len(), &reference),
        (0, &Vec::new()),
        "kotlinc diagnostics"
    );
    let krusty = errors(&result);
    assert_eq!(
        (result.krusty_code, krusty.len(), &krusty),
        (0, reference.len(), &reference),
        "krusty diagnostics differ from kotlinc\nstdout: {}\nstderr: {}",
        result.krusty_stdout,
        result.krusty_stderr
    );

    let source = kotlin
        .iter()
        .map(|(_, source)| source.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let jdk = common::jdk_modules();
    let compiled = common::compile_in_process(&source, "box", &classpath, Some(jdk.as_path()))
        .unwrap_or_else(|| {
            panic!(
                "the accepted bean must lower: {:?}",
                common::front_end_diagnostics(&source, &classpath, Some(jdk.as_path()))
            )
        });
    let box_class = common::find_box_class(&compiled).expect("box class");
    assert_eq!(
        common::run_box(&compiled, &box_class, &classpath).expect("box runner"),
        "OK"
    );
}

#[test]
fn a_non_covariant_java_bean_setter_stays_a_val_like_kotlinc() {
    let classpath = classpath(&[("Bounds.java", BOUNDS_JAVA)]);
    let result = common::compiler_diagnostics(&[("Bounds.kt", BOUNDS_KT)], &classpath);
    let expected = vec![
        located(7, 7, "'val' cannot be reassigned."),
        located(8, 7, "'val' cannot be reassigned."),
        located(9, 7, "'val' cannot be reassigned."),
        located(10, 7, "'val' cannot be reassigned."),
    ];
    let reference = common::compiler_errors(&result.reference_stderr);
    assert_eq!(result.reference_code, 1, "{}", result.reference_stderr);
    assert_eq!((reference.len(), &reference), (expected.len(), &expected));
    let krusty = errors(&result);
    assert_eq!(result.krusty_code, 1, "{}", result.krusty_stderr);
    assert_eq!((krusty.len(), krusty), (reference.len(), reference));
}
