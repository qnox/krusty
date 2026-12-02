//! Ordinary Kotlin/JVM acceptance oracle for target-gated codegen tests.
//!
//! A `DONT_TARGET_EXACT_BACKEND` directive is not a frontend verdict: many such sources are valid
//! Kotlin/JVM and differ only at runtime or in code generation. When krusty rejects one, the survey
//! invokes the pinned ordinary compiler on the same prepared source set. Only its normal compilation
//! rejection can remove the case from the positive JVM-acceptance denominator.

use crate::fx_hash::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{
    contains_directive, coroutine_sources, directive, inject_coroutine_support, module_units,
    source_modules, split_files, BoxJdk, SourceBlock,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReferenceJvmAcceptance {
    Accepted,
    Rejected,
    Unavailable(String),
}

/// JVM settings Kotlin's own test runner supplies for directive-selected test-only features.
/// Both enabling and disabling one passes through kotlinc's test-only argument check, even when
/// another directive later overrides it. Feature ownership comes from the exact release table.
pub fn reference_jvm_properties<'a>(arguments: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let table =
        crate::features::FeatureTable::for_version(crate::kotlin_version::environment_release())
            .expect("the configured reference release has a feature table");
    let needs_test_features = arguments
        .into_iter()
        .filter_map(|argument| argument.strip_prefix("-XXLanguage:"))
        .flat_map(|value| value.split(','))
        .filter_map(|value| value.strip_prefix('+').or_else(|| value.strip_prefix('-')))
        .filter_map(|name| table.get(name))
        .any(|feature| feature.test_only);
    if needs_test_features {
        vec!["-Dkotlinc.test.allow.testonly.language.features=true".to_string()]
    } else {
        Vec::new()
    }
}

struct ScratchDir(PathBuf);

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch_dir() -> Result<ScratchDir, String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "krusty_reference_jvm_{}_{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&path)
        .map_err(|error| format!("cannot create reference JVM scratch directory: {error}"))?;
    Ok(ScratchDir(path))
}

fn language_args(src: &str) -> Vec<String> {
    let features =
        crate::features::FeatureTable::for_version(crate::kotlin_version::environment_release())
            .expect("the configured reference release has a feature table");
    let mut arguments: Vec<String> = src
        .lines()
        .enumerate()
        .filter_map(|(index, line)| {
            super::directive_line(index, line)
                .trim_start()
                .strip_prefix("// LANGUAGE:")
        })
        .flat_map(|payload| payload.split([' ', ',', '\t']))
        .filter(|token| !token.is_empty())
        .flat_map(|token| features.language_arguments(token))
        .collect();
    arguments.dedup();
    arguments
}

fn write_sources(
    root: &Path,
    kotlin: &[SourceBlock],
    java: &[SourceBlock],
) -> Result<(Vec<PathBuf>, Vec<PathBuf>), String> {
    fn write_group(
        root: &Path,
        blocks: &[SourceBlock],
        kotlin: bool,
    ) -> Result<Vec<PathBuf>, String> {
        blocks
            .iter()
            .enumerate()
            .map(|(index, (name, source))| {
                let dir = root.join(index.to_string());
                std::fs::create_dir_all(&dir).map_err(|error| {
                    format!("cannot create reference source directory: {error}")
                })?;
                let file = if kotlin {
                    dir.join(format!("{name}.kt"))
                } else {
                    dir.join(name)
                };
                std::fs::write(&file, source)
                    .map_err(|error| format!("cannot write reference source: {error}"))?;
                Ok(file)
            })
            .collect()
    }

    Ok((
        write_group(&root.join("kotlin"), kotlin, true)?,
        write_group(&root.join("java"), java, false)?,
    ))
}

/// One compilation unit the oracle hands to the reference compiler.
struct ReferenceUnit<'a> {
    module_name: &'a str,
    kotlin: &'a [SourceBlock],
    java: &'a [SourceBlock],
    common_file_count: usize,
    classpath: &'a [PathBuf],
    friend_paths: &'a [PathBuf],
}

fn compile_unit(
    kotlinc: &Path,
    root: &Path,
    unit: &ReferenceUnit<'_>,
    jdk: BoxJdk<'_>,
    language_args: &[String],
) -> ReferenceJvmAcceptance {
    let ReferenceUnit {
        module_name,
        kotlin,
        java,
        common_file_count,
        classpath,
        friend_paths,
    } = *unit;
    let source_root = root.join("sources");
    let output = root.join("classes");
    if let Err(error) = std::fs::create_dir_all(&output) {
        return ReferenceJvmAcceptance::Unavailable(format!(
            "cannot create reference output directory: {error}"
        ));
    }
    if kotlin.is_empty() {
        // There is no Kotlin frontend verdict in a Java-only unit. Its output would require javac
        // orchestration before a dependent module can be graded, which this oracle must not guess.
        return if java.is_empty() {
            ReferenceJvmAcceptance::Accepted
        } else {
            ReferenceJvmAcceptance::Unavailable(
                "reference JVM oracle cannot publish a Java-only dependency unit".into(),
            )
        };
    }
    let (kotlin_paths, java_paths) = match write_sources(&source_root, kotlin, java) {
        Ok(paths) => paths,
        Err(error) => return ReferenceJvmAcceptance::Unavailable(error),
    };

    let mut command = Command::new(kotlinc);
    // The launcher forwards `-J` to this compiler JVM. The persistent test server applies the
    // same settings at process start and keeps property-distinct compiler pools.
    command.args(
        reference_jvm_properties(language_args.iter().map(String::as_str))
            .into_iter()
            .map(|property| format!("-J{property}")),
    );
    command
        .args(&kotlin_paths)
        .args(&java_paths)
        .arg("-d")
        .arg(&output)
        .arg("-module-name")
        .arg(module_name)
        .args(language_args);
    // The same JDK the gate and the survey compile this test against.
    match jdk.kotlinc_args(classpath) {
        Ok(args) => command.args(args),
        Err(error) => return ReferenceJvmAcceptance::Unavailable(error),
    };
    if !friend_paths.is_empty() {
        let friends = match std::env::join_paths(friend_paths) {
            Ok(friends) => friends,
            Err(error) => {
                return ReferenceJvmAcceptance::Unavailable(format!(
                    "invalid reference JVM friend path: {error}"
                ))
            }
        };
        command.arg(format!("-Xfriend-paths={}", friends.to_string_lossy()));
    }
    if common_file_count != 0 {
        command.arg("-Xmulti-platform");
        let common = kotlin_paths[..common_file_count]
            .iter()
            .map(|path| path.to_string_lossy())
            .collect::<Vec<_>>()
            .join(",");
        command.arg(format!("-Xcommon-sources={common}"));
    }

    match command.output() {
        Ok(result) if result.status.success() => ReferenceJvmAcceptance::Accepted,
        // Kotlin CLI exit 1 is a normal compilation rejection. Crashes, command-line errors, and
        // signals are harness failures and must never shrink krusty's conformance denominator.
        Ok(result) if result.status.code() == Some(1) => ReferenceJvmAcceptance::Rejected,
        Ok(result) => ReferenceJvmAcceptance::Unavailable(format!(
            "reference JVM compiler exited with {:?}: {}",
            result.status.code(),
            String::from_utf8_lossy(&result.stderr).trim()
        )),
        Err(error) => ReferenceJvmAcceptance::Unavailable(format!(
            "cannot execute reference JVM compiler: {error}"
        )),
    }
}

/// Ask the pinned ordinary Kotlin/JVM compiler whether it accepts the prepared codegen-test source.
///
/// `coroutine_helpers` is the same generated support source the production harness injects. The
/// caller supplies the exact directive-selected classpath and JDK used for krusty's compilation.
pub fn reference_jvm_acceptance(
    src: &str,
    fallback_stem: &str,
    classpath: &[PathBuf],
    jdk: BoxJdk<'_>,
    coroutine_helpers: &str,
) -> ReferenceJvmAcceptance {
    let Some(kotlinc) = crate::toolchain::kotlinc_path() else {
        return ReferenceJvmAcceptance::Unavailable("reference kotlinc is unavailable".into());
    };
    let scratch = match scratch_dir() {
        Ok(scratch) => scratch,
        Err(error) => return ReferenceJvmAcceptance::Unavailable(error),
    };
    let args = language_args(src);

    if contains_directive(src, "MODULE") {
        let Some(mut modules) = source_modules(src) else {
            return ReferenceJvmAcceptance::Unavailable(
                "reference JVM oracle does not support this // MODULE: shape".into(),
            );
        };
        if directive(src, "WITH_COROUTINES") {
            if let Err(error) = inject_coroutine_support(&mut modules, src, coroutine_helpers) {
                return ReferenceJvmAcceptance::Unavailable(error);
            }
        }
        let units = module_units(&modules);
        let mut outputs = HashMap::<String, PathBuf>::default();
        for unit in units {
            let mut unit_classpath = classpath.to_vec();
            let mut friends = Vec::new();
            for dependency in &unit.deps {
                let Some(output) = outputs.get(dependency) else {
                    return ReferenceJvmAcceptance::Unavailable(format!(
                        "reference JVM dependency {dependency} was not built"
                    ));
                };
                unit_classpath.push(output.clone());
                if unit.friends.contains(dependency) {
                    friends.push(output.clone());
                }
            }
            let unit_root = scratch.0.join(&unit.name);
            let result = compile_unit(
                &kotlinc,
                &unit_root,
                &ReferenceUnit {
                    module_name: &unit.name,
                    kotlin: &unit.files,
                    java: &unit.java_files,
                    common_file_count: unit.common_file_count,
                    classpath: &unit_classpath,
                    friend_paths: &friends,
                },
                jdk,
                &args,
            );
            if result != ReferenceJvmAcceptance::Accepted {
                return result;
            }
            outputs.insert(unit.name, unit_root.join("classes"));
        }
        return ReferenceJvmAcceptance::Accepted;
    }

    let (mut kotlin, java) = if contains_directive(src, "FILE") {
        match split_files(src) {
            Ok(files) => files,
            Err(error) => return ReferenceJvmAcceptance::Unavailable(error),
        }
    } else {
        (
            vec![(fallback_stem.to_string(), src.to_string())],
            Vec::new(),
        )
    };
    if directive(src, "WITH_COROUTINES") {
        match coroutine_sources(src, coroutine_helpers) {
            Ok(helpers) => kotlin.extend(helpers),
            Err(error) => return ReferenceJvmAcceptance::Unavailable(error),
        }
    }
    compile_unit(
        &kotlinc,
        &scratch.0.join("main"),
        &ReferenceUnit {
            module_name: "main",
            kotlin: &kotlin,
            java: &java,
            common_file_count: 0,
            classpath,
            friend_paths: &[],
        },
        jdk,
        &args,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_directives_become_exact_compiler_arguments() {
        assert_eq!(
            language_args("// LANGUAGE: +ContextParameters,-Feature\nfun box() = \"OK\""),
            [
                "-XXLanguage:+ContextParameters".to_string(),
                "-XXLanguage:-Feature".to_string(),
            ]
        );
    }
}
