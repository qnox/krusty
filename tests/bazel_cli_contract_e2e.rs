//! The command-line contract `tools/krusty-bazel/defs.bzl` depends on.
//!
//! The Starlark rule is not executable from this test suite — it needs a bazel invocation — but
//! everything it assumes about the krusty CLI is: a `@file` param file in Bazel's `multiline`
//! format, one argument per line; `-d <name>.jar` producing a real jar; `-module-name` naming the
//! `kotlin_module` index; `-classpath` taking colon-joined entries; and a non-zero exit when the
//! sources do not compile. A change to any of those breaks the rule silently, which is exactly what
//! this file exists to prevent.

use std::path::{Path, PathBuf};

use super::common;

fn workspace(tag: &str) -> PathBuf {
    let dir = common::scratch_dir()
        .expect("scratch directory")
        .join(format!("bazel-contract-{tag}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create workspace");
    dir
}

/// Run the krusty binary with a Bazel-shaped param file: `multiline` format (exactly one argument
/// per line, no quoting) referenced as `@path`.
fn run_with_param_file(dir: &Path, arguments: &[String]) -> std::process::Output {
    let param_file = dir.join("params.txt");
    std::fs::write(&param_file, format!("{}\n", arguments.join("\n"))).expect("write param file");
    std::process::Command::new(common::krusty_binary())
        .arg(format!("@{}", param_file.display()))
        .output()
        .expect("run krusty")
}

fn jar_entries(jar: &Path) -> Vec<String> {
    let file = std::fs::File::open(jar).expect("open jar");
    let mut archive = zip::ZipArchive::new(file).expect("read jar");
    (0..archive.len())
        .map(|index| {
            archive
                .by_index(index)
                .expect("jar entry")
                .name()
                .expect("jar entry name")
                .into_owned()
        })
        .collect()
}

/// The shape `krusty_jvm_library` emits: `-d <jar>`, `-module-name`, then the sources.
#[test]
fn a_param_file_compiles_to_a_jar() {
    let dir = workspace("jar");
    let source = dir.join("A.kt");
    std::fs::write(&source, "package demo\nfun hello(): String = \"hi\"\n").expect("write source");
    let jar = dir.join("util.jar");

    let output = run_with_param_file(
        &dir,
        &[
            "-d".to_string(),
            jar.display().to_string(),
            "-module-name".to_string(),
            "intellij.platform.util".to_string(),
            source.display().to_string(),
        ],
    );
    assert!(
        output.status.success(),
        "krusty failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let entries = jar_entries(&jar);
    assert!(
        entries.iter().any(|entry| entry == "demo/AKt.class"),
        "the compiled class must be in the jar: {entries:?}"
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry == "META-INF/intellij.platform.util.kotlin_module"),
        "-module-name names the kotlin_module index, which is how a consumer discovers this \
         module's top-level declarations: {entries:?}"
    );
}

/// `args.add_joined("-classpath", …, join_with = ":")` produces ONE argument holding every entry.
#[test]
fn a_colon_joined_classpath_resolves_a_dependency() {
    let dir = workspace("classpath");
    let dependency = dir.join("dep.jar");
    let library = dir.join("Lib.kt");
    std::fs::write(&library, "package lib\nfun shared(): Int = 41\n").expect("write library");
    let built = run_with_param_file(
        &dir,
        &[
            "-d".to_string(),
            dependency.display().to_string(),
            "-module-name".to_string(),
            "lib".to_string(),
            library.display().to_string(),
        ],
    );
    assert!(built.status.success(), "dependency must build");

    let consumer = dir.join("App.kt");
    std::fs::write(
        &consumer,
        "package app\nimport lib.shared\nfun answer(): Int = shared() + 1\n",
    )
    .expect("write consumer");
    let jar = dir.join("app.jar");
    // Two entries joined with `:`, as the rule builds them — a second, unrelated path proves the
    // separator is parsed rather than the whole string being taken as one file name.
    let classpath = format!(
        "{}:{}",
        dependency.display(),
        dir.join("absent.jar").display()
    );
    let output = run_with_param_file(
        &dir,
        &[
            "-d".to_string(),
            jar.display().to_string(),
            "-module-name".to_string(),
            "app".to_string(),
            "-classpath".to_string(),
            classpath,
            consumer.display().to_string(),
        ],
    );
    assert!(
        output.status.success(),
        "the consumer must resolve its dependency through the joined classpath: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(jar_entries(&jar).iter().any(|e| e == "app/AppKt.class"));
}

/// The rule passes the project's kotlinc flags through verbatim. The subset krusty models must
/// reach compilation rather than being mistaken for source paths; semantic gaps are refused in
/// the focused tests below.
#[test]
fn the_projects_kotlinc_flags_are_accepted() {
    let dir = workspace("flags");
    let source = dir.join("F.kt");
    std::fs::write(&source, "package demo\nfun value(): Int = 1\n").expect("write source");
    let jar = dir.join("flags.jar");
    let output = run_with_param_file(
        &dir,
        &[
            "-d".to_string(),
            jar.display().to_string(),
            "-Xjvm-default=all".to_string(),
            "-api-version".to_string(),
            "2.4".to_string(),
            "-language-version".to_string(),
            "2.4".to_string(),
            "-jvm-target".to_string(),
            "21".to_string(),
            "-XXLanguage:+AllowEagerSupertypeAccessibilityChecks".to_string(),
            source.display().to_string(),
        ],
    );
    assert!(
        output.status.success(),
        "krusty must accept the project's own flags: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(jar_entries(&jar).iter().any(|e| e == "demo/FKt.class"));
}

/// The rule forwards kotlinc's raw language-feature channel through the shared settings model. A
/// release-known feature must not be rejected by a second, hand-maintained CLI capability list;
/// the compiler phase that owns the feature consumes the same identity.
#[test]
fn a_release_known_raw_language_feature_reaches_compilation() {
    let dir = workspace("unmodeled-language-feature");
    let source = dir.join("U.kt");
    std::fs::write(&source, "package demo\nfun value(): Int = 1\n").expect("write source");
    let jar = dir.join("unmodeled-language-feature.jar");
    let output = run_with_param_file(
        &dir,
        &[
            "-d".to_string(),
            jar.display().to_string(),
            "-XXLanguage:+ErrorAboutDataClassCopyVisibilityChange".to_string(),
            source.display().to_string(),
        ],
    );
    assert!(
        output.status.success(),
        "release-known raw feature was rejected: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        jar.exists(),
        "the successful compilation must write the jar"
    );
}

/// intellij-community also sets `-progressive`. krusty models every progressive feature it turns
/// on, so the rule's action compiles under them and writes the jar. This checks only that the rule
/// surface forwards the flag; `package_qualifier_forms_e2e` compares its semantics with the
/// reference compilers.
#[test]
fn the_projects_progressive_flag_is_honored() {
    let dir = workspace("progressive");
    let source = dir.join("P.kt");
    std::fs::write(&source, "package demo\nfun value(): Int = 1\n").expect("write source");
    let jar = dir.join("progressive.jar");
    let output = run_with_param_file(
        &dir,
        &[
            "-d".to_string(),
            jar.display().to_string(),
            "-progressive".to_string(),
            source.display().to_string(),
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(jar.exists(), "a compiled action writes its jar");
}

/// A failing compile must FAIL the action. A rule whose compiler exits 0 on a broken source
/// produces an empty jar and a green build.
#[test]
fn a_broken_source_fails_the_action() {
    let dir = workspace("broken");
    let source = dir.join("B.kt");
    std::fs::write(&source, "package demo\nfun broken(): Int = nope()\n").expect("write source");
    let output = run_with_param_file(
        &dir,
        &[
            "-d".to_string(),
            dir.join("broken.jar").display().to_string(),
            source.display().to_string(),
        ],
    );
    assert!(
        !output.status.success(),
        "a source that does not compile must exit non-zero, or bazel reports success"
    );
}

/// What a persistent worker answers to `requests`, sent as bazel sends the requests of a worker it
/// does not multiplex: the next one once the one before it is answered. The worker runs the
/// requests it holds together, so requests that write the same outputs are not sent together.
fn worker_responses(requests: &str) -> String {
    responses_of(
        std::process::Command::new(common::krusty_binary()).arg("--persistent_worker"),
        requests,
    )
}

/// [`worker_responses`] of the worker `worker` starts.
fn responses_of(worker: &mut std::process::Command, requests: &str) -> String {
    use std::io::{BufRead, Write};
    let mut child = worker
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("start worker");
    let mut stdin = child.stdin.take().expect("worker stdin");
    let mut stdout = std::io::BufReader::new(child.stdout.take().expect("worker stdout"));
    let mut responses = String::new();
    for request in requests.lines() {
        writeln!(stdin, "{request}").expect("send a request");
        stdin.flush().expect("send a request");
        assert_ne!(
            stdout.read_line(&mut responses).expect("read a response"),
            0,
            "the worker answers every request"
        );
    }
    drop(stdin);
    // Nothing is left to answer, and the worker ends with its input.
    assert_eq!(
        stdout.read_line(&mut responses).expect("read to the end"),
        0
    );
    assert!(child.wait().expect("worker exit").success());
    responses
}

/// The PERSISTENT WORKER, driven exactly as bazel drives it: line-delimited JSON work requests on
/// stdin, one response per request on stdout, from a single reused process.
///
/// This is the binary-side end-to-end proof for `use_worker = True`: translation unit tests cover
/// the argument surface, while this exercises the real long-lived binary and declared outputs. The
/// Starlark action itself is covered by the real Bazel smoke described in `tools/krusty-bazel/intellij.md`.
#[test]
fn the_persistent_worker_serves_intellijs_argument_surface() {
    let dir = workspace("worker");
    let source = dir.join("I.kt");
    std::fs::write(
        &source,
        "package demo\ninterface I { fun f(): String = \"f\" }\nclass C : I\nfun use(s: String): Int = s.length\n",
    )
    .expect("write source");
    let jar = dir.join("demo.jar");
    let disable_jar = dir.join("demo-disable.jar");
    let forwarded_jar = dir.join("forwarded.jar");
    let abi = dir.join("demo.abi.jar");
    let cri = dir.join("demo.kotlinCriStorage");

    // Request 1 is the options intellij-community actually builds with, including `--progressive`,
    // whose features are all modeled. Request 2 supplies codegen decisions through the rule's
    // `kotlinc_opts` passthrough ONLY: worker defaults must not overwrite them. Request 3 counts
    // Java sources its `--srcs` does not list and must be refused. Requests 4 and 5 prove the
    // refusal leaves the worker alive;
    // request 5 is request 1 without `--progressive` and writes every declared output.
    let requests = format!(
        concat!(
            r#"{{"arguments":["--target_label","//demo:demo","--kotlin_module_name","intellij.demo","#,
            r#""--jvm_default","no-compatibility","--x_lambdas","indy","--x_sam_conversions","indy","#,
            r#""--x_no_param_assertions","--x_no_call_assertions","--progressive","--warn","off","#,
            r#""--srcs","{src}","--out","{jar}","--abi-out","{abi}","--kotlin-cri-out","{cri}","#,
            r#""--java-count","0"],"requestId":1}}"#,
            "\n",
            r#"{{"arguments":["--kotlinc-arg","-Xjvm-default=all","--kotlinc-arg","-Xno-param-assertions","--srcs","{src}","--out","{forwarded_jar}"],"requestId":2}}"#,
            "\n",
            r#"{{"arguments":["--srcs","{src}","--out","{jar}","--java-count","4"],"requestId":3}}"#,
            "\n",
            r#"{{"arguments":["--srcs","{src}","--out","{disable_jar}","--jvm_default","disable"],"requestId":4}}"#,
            "\n",
            r#"{{"arguments":["--target_label","//demo:demo","--kotlin_module_name","intellij.demo","#,
            r#""--jvm_default","no-compatibility","--x_lambdas","indy","--x_sam_conversions","indy","#,
            r#""--x_no_param_assertions","--x_no_call_assertions","--warn","off","#,
            r#""--srcs","{src}","--out","{jar}","--abi-out","{abi}","--kotlin-cri-out","{cri}","#,
            r#""--java-count","0"],"requestId":5}}"#,
            "\n"
        ),
        src = source.display(),
        jar = jar.display(),
        disable_jar = disable_jar.display(),
        forwarded_jar = forwarded_jar.display(),
        abi = abi.display(),
        cri = cri.display()
    );

    let text = worker_responses(&requests);
    let lines: Vec<&str> = text.lines().filter(|line| !line.is_empty()).collect();
    assert_eq!(
        lines,
        [
            r#"{"exitCode":0,"output":"","requestId":1}"#,
            // What the forwarded option makes the compilation print reaches the response.
            r#"{"exitCode":0,"output":"warning: the argument '-Xjvm-default' is deprecated since Kotlin 2.2.0. It will be removed in one of the future releases. Use `-jvm-default` instead.\n","requestId":2}"#,
            r#"{"exitCode":1,"output":"krusty: malformed work request: --java-count 4, but --srcs lists 0 Java source(s)","requestId":3}"#,
            r#"{"exitCode":0,"output":"","requestId":4}"#,
            r#"{"exitCode":0,"output":"","requestId":5}"#,
        ],
        "one exact response per request: {text}"
    );

    // Every DECLARED output exists, or bazel fails the action.
    for declared in [&jar, &abi, &cri] {
        assert!(declared.exists(), "{} must be written", declared.display());
    }
    // `--jvm_default no-compatibility` reached the emitter: no compatibility holder in the jar.
    let entries = jar_entries(&jar);
    assert!(
        entries.iter().any(|entry| entry == "demo/I.class"),
        "{entries:?}"
    );
    // Request 4 asked for `disable`, whose whole point is the holder the other mode omits. Its own
    // jar keeps the two shapes apart — writing both to one output would just prove the later write.
    let disable_entries = jar_entries(&disable_jar);
    assert!(
        disable_entries
            .iter()
            .any(|entry| entry.contains("DefaultImpls")),
        "disable moves the bodies to the holder: {disable_entries:?}"
    );
    assert!(
        !entries.iter().any(|entry| entry.contains("DefaultImpls")),
        "no-compatibility emits no $DefaultImpls: {entries:?}"
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry == "META-INF/intellij.demo.kotlin_module"),
        "--kotlin_module_name reached the compiler: {entries:?}"
    );

    let forwarded_entries = jar_entries(&forwarded_jar);
    assert!(
        !forwarded_entries
            .iter()
            .any(|entry| entry.contains("DefaultImpls")),
        "forwarded -Xjvm-default=all must not be overwritten: {forwarded_entries:?}"
    );
    let forwarded_code = common::javap(&[
        "-c",
        "-p",
        "-classpath",
        &forwarded_jar.to_string_lossy(),
        "demo.IKt",
    ])
    .expect("inspect forwarded worker output");
    assert!(
        !forwarded_code.contains("checkNotNullParameter"),
        "forwarded -Xno-param-assertions must not be overwritten:\n{forwarded_code}"
    );
}

/// What a compilation prints belongs to its request. The worker answers with it in the response,
/// which bazel shows with the action, and writes nothing to its own standard error: that is one
/// stream for every request the worker is serving, kept in a log nobody is shown.
#[test]
fn the_persistent_worker_answers_with_what_a_compilation_prints() {
    use std::io::Write;

    let dir = workspace("worker-prints");
    let source = dir.join("F.kt");
    std::fs::write(&source, "fun f() = 1\n").expect("write source");
    // Diagnostics name a file under the working directory by its path from there.
    let here = std::env::current_dir().expect("working directory");
    let location = source.strip_prefix(&here).unwrap_or(&source).display();
    let printed = format!(
        "{location}:1:1: warning: visibility must be specified in explicit API mode.\n\
         fun f() = 1\n\
         ^^^^^\n\
         {location}:1:5: warning: return type must be specified in explicit API mode.\n\
         fun f() = 1\n    ^\n"
    );

    // The same compilation as a command line prints the warnings to standard error.
    let command_line = std::process::Command::new(common::krusty_binary())
        .arg("-Xexplicit-api=warning")
        .arg("-d")
        .arg(dir.join("command-line.jar"))
        .arg(&source)
        .output()
        .expect("run krusty");
    assert!(command_line.status.success());
    assert_eq!(String::from_utf8_lossy(&command_line.stderr), printed);

    let mut worker = std::process::Command::new(common::krusty_binary())
        .arg("--persistent_worker")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("start worker");
    let json = |text: &str| {
        text.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
    };
    writeln!(
        worker.stdin.take().expect("worker stdin"),
        r#"{{"arguments":["--kotlinc-arg","-Xexplicit-api=warning","--srcs","{}","--out","{}"],"requestId":1}}"#,
        json(&source.to_string_lossy()),
        json(&dir.join("worker.jar").to_string_lossy()),
    )
    .expect("send the request");
    let answered = worker.wait_with_output().expect("worker exit");
    assert!(answered.status.success());
    assert_eq!(
        String::from_utf8_lossy(&answered.stdout),
        format!(
            "{{\"exitCode\":0,\"output\":\"{}\",\"requestId\":1}}\n",
            json(&printed)
        )
    );
    assert_eq!(String::from_utf8_lossy(&answered.stderr), "");
}

/// A mixed target, as intellij-community's builder compiles it: the Kotlin reads the Java as
/// declarations, javac compiles the Java against the Kotlin classes, and both land in one jar.
/// Each half calls the other, so neither compiles alone.
#[test]
fn the_persistent_worker_compiles_a_mixed_kotlin_and_java_target() {
    let dir = workspace("worker-mixed");
    let kotlin = dir.join("Mixed.kt");
    std::fs::write(
        &kotlin,
        concat!(
            "package demo\n",
            "class Greeter { fun greet(): String = Names.who() }\n",
            "fun box(): String = if (Names.twice() == \"java!\") \"OK\" else Names.twice()\n",
        ),
    )
    .expect("write Kotlin source");
    let java = dir.join("Names.java");
    std::fs::write(
        &java,
        concat!(
            "package demo;\n",
            "public class Names {\n",
            "  public static String who() { return \"java\"; }\n",
            "  public static String twice() { return new Greeter().greet() + \"!\"; }\n",
            "}\n",
        ),
    )
    .expect("write Java source");
    let broken = dir.join("Broken.java");
    std::fs::write(
        &broken,
        "package demo;\npublic class Broken { int f() { return missing(); } }\n",
    )
    .expect("write broken Java source");
    let jar = dir.join("mixed.jar");
    let broken_jar = dir.join("broken.jar");
    let stdlib = common::stdlib_jar();

    let requests = format!(
        concat!(
            r#"{{"arguments":["--kotlin_module_name","intellij.mixed","--jvm_target","17","#,
            r#""--srcs","{kotlin}","{java}","--cp","{stdlib}","--out","{jar}","--java-count","1"],"#,
            r#""requestId":1}}"#,
            "\n",
            r#"{{"arguments":["--srcs","{kotlin}","{java}","{broken}","--cp","{stdlib}","#,
            r#""--out","{broken_jar}","--java-count","2"],"requestId":2}}"#,
            "\n",
        ),
        kotlin = kotlin.display(),
        java = java.display(),
        broken = broken.display(),
        stdlib = stdlib.display(),
        jar = jar.display(),
        broken_jar = broken_jar.display(),
    );
    let mut worker = std::process::Command::new(common::krusty_binary());
    worker
        .arg("--persistent_worker")
        .env("JAVA_HOME", common::java_home())
        // The JDK prints a "Picked up" line for each of these, which is the machine's, not javac's.
        .env_remove("JAVA_TOOL_OPTIONS")
        .env_remove("_JAVA_OPTIONS")
        .env_remove("JDK_JAVA_OPTIONS");
    let text = responses_of(&mut worker, &requests);
    let lines: Vec<&str> = text.lines().filter(|line| !line.is_empty()).collect();
    // javac's own report of the broken source, whole, after the Kotlin half compiled.
    let javac_report = format!(
        concat!(
            "krusty: javac failed (exit status: 1):\n",
            "{broken}:2: error: cannot find symbol\n",
            "public class Broken {{ int f() {{ return missing(); }} }}\n",
            "                                       ^\n",
            "  symbol:   method missing()\n",
            "  location: class Broken\n",
            "1 error\n",
            "\n",
        ),
        broken = broken.display()
    );
    let escaped = javac_report
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
    assert_eq!(
        lines,
        [
            r#"{"exitCode":0,"output":"","requestId":1}"#.to_string(),
            format!(r#"{{"exitCode":1,"output":"{escaped}","requestId":2}}"#),
        ],
        "one exact response per request: {text}"
    );

    let mut entries = jar_entries(&jar);
    entries.sort();
    assert_eq!(
        entries,
        [
            "META-INF/MANIFEST.MF",
            "META-INF/intellij.mixed.kotlin_module",
            "demo/Greeter.class",
            "demo/MixedKt.class",
            "demo/Names.class",
        ]
    );
    let file = std::fs::File::open(&jar).expect("open jar");
    let mut archive = zip::ZipArchive::new(file).expect("read jar");
    let classes: Vec<(String, Vec<u8>)> = ["demo/Greeter", "demo/MixedKt", "demo/Names"]
        .iter()
        .map(|name| {
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(
                &mut archive
                    .by_name(&format!("{name}.class"))
                    .expect("class entry"),
                &mut bytes,
            )
            .expect("read class");
            (name.to_string(), bytes)
        })
        .collect();
    assert_eq!(
        common::run_box(&classes, "demo.MixedKt", &[stdlib]).as_deref(),
        Some("OK")
    );
}

/// `--abi-out` filters Java classes to their ABI surface (`IJAR_COMPLIANT`) while keeping Kotlin
/// classes intact, so a downstream consumer compiles without unexported private dependencies
/// (for example `CollectionFactory.adaptStrategy` in `intellij-community`).
#[test]
fn the_persistent_worker_filters_java_classes_in_the_abi_jar() {
    let dir = workspace("worker-java-abi");
    let (ann_dir, _) = common::javac_compile(
        &[(
            "NotNull.java".to_string(),
            concat!(
                "package org.jetbrains.annotations;\n",
                "import java.lang.annotation.*;\n",
                "@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER, ElementType.TYPE_USE})\n",
                "@Retention(RetentionPolicy.CLASS)\n",
                "public @interface NotNull {}\n",
            )
            .to_string(),
        )],
        &[],
    )
    .expect("compile annotation dependency");
    let (ext_dir, _) = common::javac_compile(
        &[
            (
                "Hash.java".to_string(),
                "package ext;\npublic interface Hash {\n  interface Strategy<K> {}\n}\n"
                    .to_string(),
            ),
            (
                "HashingStrategy.java".to_string(),
                "package ext;\npublic interface HashingStrategy<K> {}\n".to_string(),
            ),
        ],
        &[],
    )
    .expect("compile unexported dependency");

    let kotlin = dir.join("Helper.kt");
    std::fs::write(&kotlin, "package demo\nfun helper(): String = \"ok\"\n").expect("write kotlin");
    let java = dir.join("CollectionFactory.java");
    std::fs::write(
        &java,
        concat!(
            "package demo;\n",
            "import ext.Hash;\n",
            "import ext.HashingStrategy;\n",
            "import org.jetbrains.annotations.NotNull;\n",
            "public class CollectionFactory {\n",
            "  private static int secretField;\n",
            "  static { secretField = 1; }\n",
            "  private static @NotNull <K> Hash.Strategy<K> adaptStrategy(@NotNull HashingStrategy<? super K> s) {\n",
            "    return new Hash.Strategy<K>() {};\n",
            "  }\n",
            "  public static void use() {}\n",
            "}\n",
        ),
    )
    .expect("write java");

    let jar = dir.join("demo.jar");
    let abi_jar = dir.join("demo.abi.jar");
    let stdlib = common::stdlib_jar();
    let request = format!(
        concat!(
            r#"{{"arguments":["--kotlin_module_name","intellij.demo","--jvm_target","17","#,
            r#""--srcs","{kotlin}","{java}","#,
            r#""--cp","{stdlib}","{ann}","{ext}","#,
            r#""--out","{jar}","--abi-out","{abi}","--java-count","1"],"requestId":1}}"#,
            "\n",
        ),
        kotlin = kotlin.display(),
        java = java.display(),
        stdlib = stdlib.display(),
        ann = ann_dir.display(),
        ext = ext_dir.display(),
        jar = jar.display(),
        abi = abi_jar.display(),
    );

    let mut child = std::process::Command::new(common::krusty_binary())
        .arg("--persistent_worker")
        .env("JAVA_HOME", common::java_home())
        .env_remove("JAVA_TOOL_OPTIONS")
        .env_remove("_JAVA_OPTIONS")
        .env_remove("JDK_JAVA_OPTIONS")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("start worker");
    use std::io::Write;
    child
        .stdin
        .take()
        .expect("worker stdin")
        .write_all(request.as_bytes())
        .expect("send request");
    let output = child.wait_with_output().expect("worker exit");
    let text = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        text.lines().filter(|l| !l.is_empty()).collect::<Vec<_>>(),
        [r#"{"exitCode":0,"output":"","requestId":1}"#],
        "unexpected worker response: {text}"
    );

    let mut full_entries = jar_entries(&jar);
    full_entries.sort();
    assert_eq!(
        full_entries,
        [
            "META-INF/MANIFEST.MF",
            "META-INF/intellij.demo.kotlin_module",
            "demo/CollectionFactory$1.class",
            "demo/CollectionFactory.class",
            "demo/HelperKt.class",
        ]
    );
    let mut abi_entries = jar_entries(&abi_jar);
    abi_entries.sort();
    assert_eq!(
        abi_entries,
        [
            "META-INF/MANIFEST.MF",
            "META-INF/intellij.demo.kotlin_module",
            "demo/CollectionFactory.class",
            "demo/HelperKt.class",
        ]
    );

    let abi_javap = common::javap(&[
        "-p",
        "-v",
        "-classpath",
        &abi_jar.to_string_lossy(),
        "demo.CollectionFactory",
    ])
    .expect("inspect filtered ABI class");
    let (_, abi_members) = abi_javap
        .split_once("\n{\n")
        .unwrap_or_else(|| panic!("expected class body in javap output: {abi_javap}"));
    assert!(!abi_members.contains("secretField"), "{abi_javap}");
    assert!(!abi_members.contains("adaptStrategy"), "{abi_javap}");
    assert!(!abi_members.contains("<clinit>"), "{abi_javap}");
    assert!(!abi_members.contains("Code:"), "{abi_javap}");
    assert!(
        abi_members.contains("public static void use();"),
        "{abi_javap}"
    );

    // Downstream javac (including JDK 25 when available) compiles against `demo.abi.jar` + `ann`
    // without `ext` on the classpath; compiling against the unfiltered `jar` on JDK 25 fails with
    // `Cannot attach type annotations ... to CollectionFactory.adaptStrategy`.
    let jdks = common::jdk_homes::available_jdks(&[25]);
    let target = common::JavacTarget {
        home: jdks.get(&25).cloned(),
        release: None,
        preview: false,
    };
    let (consumer_dir, _) = common::javac_compile_on(
        &target,
        &[(
            "Consumer.java".to_string(),
            concat!(
                "package consumer;\n",
                "import static demo.CollectionFactory.*;\n",
                "public class Consumer {\n",
                "  void run() { use(); }\n",
                "}\n",
            )
            .to_string(),
        )],
        &[abi_jar, ann_dir],
        &[],
        &[],
    )
    .expect("downstream javac compiles against filtered ABI jar without unexported ext deps");
    let _ = std::fs::remove_dir_all(consumer_dir.parent().unwrap());
}

/// Real `kotlinc`, `javac`, and `javap` must read `.abi.jar` entries compiled from Java classes
/// containing `invokedynamic` / `BootstrapMethods` (string concatenation, lambdas, anonymous enum
/// subclasses, and Java records) without crashing ASM `ClassReader.readBootstrapMethodsAttribute`.
#[test]
fn the_persistent_worker_abi_jar_with_invokedynamic_is_readable_by_kotlinc_and_javac() {
    use std::io::Write;
    let dir = workspace("worker-java-abi-invokedynamic");
    let (ann_dir, _) = common::javac_compile(
        &[(
            "NotNull.java".to_string(),
            concat!(
                "package org.jetbrains.annotations;\n",
                "import java.lang.annotation.*;\n",
                "@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER, ElementType.TYPE_USE})\n",
                "@Retention(RetentionPolicy.CLASS)\n",
                "public @interface NotNull {}\n",
            )
            .to_string(),
        )],
        &[],
    )
    .expect("compile annotation dependency");
    let (ext_dir, _) = common::javac_compile(
        &[(
            "InternalType.java".to_string(),
            "package ext;\npublic interface InternalType {}\n".to_string(),
        )],
        &[],
    )
    .expect("compile unexported dependency");

    let kotlin = dir.join("Helper.kt");
    std::fs::write(&kotlin, "package demo\nfun helper(): String = \"ok\"\n").expect("write kotlin");
    let segment = dir.join("Segment.java");
    std::fs::write(
        &segment,
        concat!(
            "package demo;\n",
            "import ext.InternalType;\n",
            "import java.util.function.Supplier;\n",
            "import org.jetbrains.annotations.NotNull;\n",
            "public interface Segment {\n",
            "  default @NotNull String describe(int x) { return \"seg:\" + x; }\n",
            "  default Supplier<String> supplier() { return () -> describe(1); }\n",
            "  private static void helper(@NotNull InternalType x) {}\n",
            "}\n",
        ),
    )
    .expect("write Segment.java");
    let loading_state = dir.join("LoadingState.java");
    std::fs::write(
        &loading_state,
        concat!(
            "package demo;\n",
            "import ext.InternalType;\n",
            "import java.util.function.Supplier;\n",
            "public enum LoadingState {\n",
            "  A { @Override public String label() { return \"a:\" + ordinal(); } },\n",
            "  B { @Override public String label() { return \"b\"; } };\n",
            "  private static int secret;\n",
            "  private static InternalType hidden() { return null; }\n",
            "  public abstract String label();\n",
            "  public static Supplier<String> lazyLabel(LoadingState s) { return () -> s.label() + \"!\"; }\n",
            "}\n",
        ),
    )
    .expect("write LoadingState.java");
    let build_env = dir.join("BuildEnv.java");
    std::fs::write(
        &build_env,
        concat!(
            "package demo;\n",
            "import ext.InternalType;\n",
            "public record BuildEnv(int id, String name) {\n",
            "  private static InternalType secret() { return null; }\n",
            "}\n",
        ),
    )
    .expect("write BuildEnv.java");

    let jar = dir.join("demo.jar");
    let abi_jar = dir.join("demo.abi.jar");
    let stdlib = common::stdlib_jar();
    let request = format!(
        concat!(
            r#"{{"arguments":["--kotlin_module_name","intellij.demo","--jvm_target","17","#,
            r#""--srcs","{kotlin}","{segment}","{loading_state}","{build_env}","#,
            r#""--cp","{stdlib}","{ann}","{ext}","#,
            r#""--out","{jar}","--abi-out","{abi}","--java-count","3"],"requestId":1}}"#,
            "\n",
        ),
        kotlin = kotlin.display(),
        segment = segment.display(),
        loading_state = loading_state.display(),
        build_env = build_env.display(),
        stdlib = stdlib.display(),
        ann = ann_dir.display(),
        ext = ext_dir.display(),
        jar = jar.display(),
        abi = abi_jar.display(),
    );

    let mut child = std::process::Command::new(common::krusty_binary())
        .arg("--persistent_worker")
        .env("JAVA_HOME", common::java_home())
        .env_remove("JAVA_TOOL_OPTIONS")
        .env_remove("_JAVA_OPTIONS")
        .env_remove("JDK_JAVA_OPTIONS")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("start worker");
    child
        .stdin
        .take()
        .expect("worker stdin")
        .write_all(request.as_bytes())
        .expect("send request");
    let output = child.wait_with_output().expect("worker exit");
    let text = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        text.lines().filter(|l| !l.is_empty()).collect::<Vec<_>>(),
        [r#"{"exitCode":0,"output":"","requestId":1}"#],
        "unexpected worker response: {text}"
    );

    let mut abi_entries = jar_entries(&abi_jar);
    abi_entries.sort();
    assert_eq!(
        abi_entries,
        [
            "META-INF/MANIFEST.MF",
            "META-INF/intellij.demo.kotlin_module",
            "demo/BuildEnv.class",
            "demo/HelperKt.class",
            "demo/LoadingState.class",
            "demo/Segment.class",
        ]
    );

    let abi_javap = common::javap(&[
        "-p",
        "-v",
        "-classpath",
        &abi_jar.to_string_lossy(),
        "demo.Segment",
        "demo.LoadingState",
        "demo.BuildEnv",
    ])
    .expect("inspect filtered ABI classes with javap");
    assert!(!abi_javap.contains("\nBootstrapMethods:"), "{abi_javap}");
    assert!(!abi_javap.contains("InvokeDynamic"), "{abi_javap}");
    assert!(!abi_javap.contains("\n    Code:"), "{abi_javap}");
    assert!(!abi_javap.contains("ACC_PRIVATE"), "{abi_javap}");

    // Downstream real kotlinc must compile against `demo.abi.jar` + `ann` without `ext`.
    let kt_consumer = dir.join("KotlinConsumer.kt");
    std::fs::write(
        &kt_consumer,
        concat!(
            "package consumer\n",
            "import demo.BuildEnv\n",
            "import demo.LoadingState\n",
            "import demo.Segment\n",
            "class Impl : Segment\n",
            "fun run(): String = Impl().describe(1) + LoadingState.A.label() + LoadingState.lazyLabel(LoadingState.A).get() + BuildEnv(1, \"ok\").name()\n",
        ),
    )
    .expect("write KotlinConsumer.kt");
    let kt_classpath =
        std::env::join_paths([abi_jar.as_path(), ann_dir.as_path(), stdlib.as_path()])
            .expect("join kotlinc classpath");
    let kt_out = dir.join("consumer-kt.jar");
    let (kt_code, kt_stderr) = common::kotlinc_server::kotlinc_compile_unrecorded(&[
        "-classpath".to_string(),
        kt_classpath.to_string_lossy().into_owned(),
        "-d".to_string(),
        kt_out.display().to_string(),
        kt_consumer.display().to_string(),
    ])
    .expect("reference kotlinc is provisioned");
    assert_eq!(
        kt_code, 0,
        "kotlinc failed reading filtered ABI jar:\n{kt_stderr}"
    );
    assert!(
        kt_stderr.trim().is_empty(),
        "unexpected kotlinc diagnostics:\n{kt_stderr}"
    );

    // Downstream javac (including JDK 25 when available) must also compile against `demo.abi.jar`.
    let jdks = common::jdk_homes::available_jdks(&[25]);
    let target = common::JavacTarget {
        home: jdks.get(&25).cloned(),
        release: None,
        preview: false,
    };
    let (consumer_dir, _) = common::javac_compile_on(
        &target,
        &[(
            "JavaConsumer.java".to_string(),
            concat!(
                "package consumer;\n",
                "import demo.*;\n",
                "public class JavaConsumer implements Segment {\n",
                "  String run() {\n",
                "    return describe(1) + LoadingState.A.label() + LoadingState.lazyLabel(LoadingState.B).get() + new BuildEnv(1, \"ok\").name();\n",
                "  }\n",
                "}\n",
            )
            .to_string(),
        )],
        &[abi_jar, ann_dir],
        &[],
        &[],
    )
    .expect("downstream javac compiles against filtered ABI jar without unexported ext deps");
    let _ = std::fs::remove_dir_all(consumer_dir.parent().unwrap());
}

#[test]
fn the_persistent_worker_handles_concurrent_mixed_requests() {
    use std::io::Write;
    let dir = workspace("worker-concurrent-mixed");
    let first_dir = dir.join("first");
    let second_dir = dir.join("second");
    std::fs::create_dir_all(&first_dir).expect("create first dir");
    std::fs::create_dir_all(&second_dir).expect("create second dir");

    let kt1 = first_dir.join("One.kt");
    std::fs::write(&kt1, "package one\nfun greet(): String = JavaOne.hello()\n")
        .expect("write One.kt");
    let j1 = first_dir.join("JavaOne.java");
    std::fs::write(
        &j1,
        "package one;\npublic class JavaOne { public static String hello() { return \"one\"; } }\n",
    )
    .expect("write JavaOne.java");
    let jar1 = first_dir.join("one.jar");
    let abi1 = first_dir.join("one.abi.jar");

    let kt2 = second_dir.join("Two.kt");
    std::fs::write(&kt2, "package two\nfun greet(): String = JavaTwo.hello()\n")
        .expect("write Two.kt");
    let j2 = second_dir.join("JavaTwo.java");
    std::fs::write(
        &j2,
        "package two;\npublic class JavaTwo { public static String hello() { return \"two\"; } }\n",
    )
    .expect("write JavaTwo.java");
    let jar2 = second_dir.join("two.jar");
    let abi2 = second_dir.join("two.abi.jar");

    let stdlib = common::stdlib_jar();
    let requests = format!(
        concat!(
            r#"{{"arguments":["--kotlin_module_name","mod.one","--jvm_target","17","--srcs","{kt1}","{j1}","--cp","{stdlib}","--out","{jar1}","--abi-out","{abi1}","--java-count","1"],"requestId":11}}"#,
            "\n",
            r#"{{"arguments":["--kotlin_module_name","mod.two","--jvm_target","17","--srcs","{kt2}","{j2}","--cp","{stdlib}","--out","{jar2}","--abi-out","{abi2}","--java-count","1"],"requestId":22}}"#,
            "\n",
        ),
        kt1 = kt1.display(),
        j1 = j1.display(),
        jar1 = jar1.display(),
        abi1 = abi1.display(),
        kt2 = kt2.display(),
        j2 = j2.display(),
        jar2 = jar2.display(),
        abi2 = abi2.display(),
        stdlib = stdlib.display(),
    );

    let mut worker = std::process::Command::new(common::krusty_binary());
    worker
        .arg("--persistent_worker")
        .env("JAVA_HOME", common::java_home())
        .env_remove("JAVA_TOOL_OPTIONS")
        .env_remove("_JAVA_OPTIONS")
        .env_remove("JDK_JAVA_OPTIONS")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped());
    let mut child = worker.spawn().expect("start worker");
    {
        let mut stdin = child.stdin.take().expect("worker stdin");
        stdin
            .write_all(requests.as_bytes())
            .expect("send both requests simultaneously");
    }
    let output = child.wait_with_output().expect("worker exit");
    assert!(
        output.status.success(),
        "worker exited {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    let mut lines: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
    lines.sort();
    assert_eq!(
        lines,
        [
            r#"{"exitCode":0,"output":"","requestId":11}"#,
            r#"{"exitCode":0,"output":"","requestId":22}"#,
        ],
        "expected both concurrent requests to succeed: {text}"
    );
    assert!(jar1.is_file() && abi1.is_file());
    assert!(jar2.is_file() && abi2.is_file());
    let mut entries1 = jar_entries(&jar1);
    entries1.sort();
    assert_eq!(
        entries1,
        [
            "META-INF/MANIFEST.MF",
            "META-INF/mod.one.kotlin_module",
            "one/JavaOne.class",
            "one/OneKt.class",
        ]
    );
    let mut entries2 = jar_entries(&jar2);
    entries2.sort();
    assert_eq!(
        entries2,
        [
            "META-INF/MANIFEST.MF",
            "META-INF/mod.two.kotlin_module",
            "two/JavaTwo.class",
            "two/TwoKt.class",
        ]
    );
}
