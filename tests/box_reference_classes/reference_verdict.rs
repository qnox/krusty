//! Reference compilation failures, kept typed from process status onward so a caller never
//! decides a verdict from message text.

use std::fmt;
use std::path::Path;

/// kotlinc's `COMPILATION_ERROR` exit status. Every other nonzero status is an internal error, a
/// crash, or a driver failure, none of which says anything about the program.
const COMPILATION_ERROR: i32 = 1;

/// The cache marker of a reference rejection: the rejecting module's name on the first line, then
/// kotlinc's complete diagnostics. Earlier layouts recorded one rendered line under `FAILED`, which
/// kept neither the status nor the diagnostics, so such an entry is never read as a verdict.
const REJECTED_MARKER: &str = "REJECTED";
/// The cache marker of a refused command line: the module's name, kotlinc's exit status, then its
/// complete output.
const REFUSED_MARKER: &str = "REFUSED";
/// The cache marker of a case whose Java javac refuses: the module's name, then the runner's
/// complete answer.
const JAVAC_REFUSED_MARKER: &str = "JAVAC_REFUSED";
/// Markers earlier layouts published and no reader consults: `FAILED` kept one rendered line of a
/// rejection, and `NO_VERDICT` recorded every javac failure, whether or not javac had judged the
/// sources.
const RETIRED_FAILURE_MARKERS: [&str; 2] = ["FAILED", "NO_VERDICT"];

/// Every marker a cached failure is published under. A reader that predates a marker finds no
/// entry there and compiles the case itself, so adding one never changes what an older harness
/// reads.
pub(super) const FAILURE_MARKERS: [&str; 3] =
    [REJECTED_MARKER, REFUSED_MARKER, JAVAC_REFUSED_MARKER];

/// Why a reference compile produced no class inventory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReferenceFailure {
    /// kotlinc exited with `COMPILATION_ERROR` and reported an error at a Kotlin source position:
    /// the reference rejects the program. `diagnostics` is kotlinc's complete output.
    Rejected { module: String, diagnostics: String },
    /// kotlinc exited with `COMPILATION_ERROR` before reading a source: it refused the command line
    /// the case selects (`error: <message>` lines, none anchored at a source position).
    /// `diagnostics` is its complete output.
    CommandLineRefused {
        module: String,
        code: i32,
        diagnostics: String,
    },
    /// kotlinc finished without a verdict: an internal error or crash status, or a compilation
    /// error that is neither anchored at a source position nor a command-line refusal.
    /// `diagnostics` is its complete output.
    KotlincNoVerdict {
        module: String,
        code: i32,
        diagnostics: String,
    },
    /// javac exited with its `ERROR` status on the case's Java: it refuses those sources, so the
    /// reference gives no verdict on the case. `output` is the runner's complete answer.
    JavacRefused { module: String, output: String },
    /// The reference gave no verdict for a reason that is not kotlinc's own: the case's shape or a
    /// directive is one the oracle does not model, or javac ended without judging the sources (a
    /// system error, an abnormal end, a failure of its runner).
    NoVerdict(String),
    /// The harness could not observe the reference at all: a missing tool or JDK, its
    /// configuration, a scratch directory, or a transport failure. Never a property of the case.
    Harness(String),
}

impl fmt::Display for ReferenceFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReferenceFailure::Rejected {
                module,
                diagnostics,
            } => {
                let error = source_error(diagnostics).unwrap_or_default();
                write!(formatter, "reference module {module}: {}", error.trim())
            }
            ReferenceFailure::CommandLineRefused {
                module,
                diagnostics,
                ..
            } => write!(
                formatter,
                "reference module {module}: command line refused: {}",
                refusals(diagnostics).join("; ")
            ),
            ReferenceFailure::KotlincNoVerdict {
                module,
                code,
                diagnostics,
            } => {
                let summary = diagnostics
                    .lines()
                    .find(|line| line.contains("error"))
                    .or_else(|| diagnostics.lines().find(|line| !line.trim().is_empty()))
                    .unwrap_or("no output");
                write!(
                    formatter,
                    "reference module {module}: exit code {code}: {}",
                    summary.trim()
                )
            }
            ReferenceFailure::JavacRefused { module, output } => write!(
                formatter,
                "reference module {module}: javac rejected the Java sources\n{output}"
            ),
            ReferenceFailure::NoVerdict(reason) | ReferenceFailure::Harness(reason) => {
                formatter.write_str(reason)
            }
        }
    }
}

/// The messages kotlinc refused the command line with, in order: each `error: <message>` line with
/// the continuation lines that follow it (a message may list the offenders on the next line).
pub fn refusals(diagnostics: &str) -> Vec<String> {
    let mut messages: Vec<String> = Vec::new();
    let mut open = false;
    for line in diagnostics.lines() {
        if let Some(message) = line.strip_prefix("error: ") {
            messages.push(message.trim_end().to_string());
            open = true;
        } else if line.starts_with("info: ") || line.starts_with("warning: ") {
            open = false;
        } else if open {
            if let Some(last) = messages.last_mut() {
                last.push('\n');
                last.push_str(line.trim_end());
            }
        }
    }
    messages
}

/// The first error kotlinc anchored at a Kotlin source position.
fn source_error(diagnostics: &str) -> Option<&str> {
    diagnostics
        .lines()
        .find(|line| line.contains(".kt:") && line.contains(": error:"))
}

/// Classify one kotlinc invocation of `module`: `None` is a server that never answered.
pub(super) fn kotlinc_outcome(
    module: &str,
    outcome: Option<(i32, String)>,
) -> Result<(), ReferenceFailure> {
    let Some((code, diagnostics)) = outcome else {
        return Err(ReferenceFailure::Harness("kotlinc unavailable".to_string()));
    };
    let module = module.to_string();
    match code {
        0 => Ok(()),
        COMPILATION_ERROR if source_error(&diagnostics).is_some() => {
            Err(ReferenceFailure::Rejected {
                module,
                diagnostics,
            })
        }
        COMPILATION_ERROR if !refusals(&diagnostics).is_empty() => {
            Err(ReferenceFailure::CommandLineRefused {
                module,
                code,
                diagnostics,
            })
        }
        code => Err(ReferenceFailure::KotlincNoVerdict {
            module,
            code,
            diagnostics,
        }),
    }
}

/// The prefix the pooled runner answers with when javac exits with its `ERROR` status, which is
/// its refusal of the sources. Every other failure of the runner carries another prefix.
const JAVAC_SOURCE_ERROR: &str = "ERROR:javac:";

/// Classify one javac invocation of `module` through the pooled runner: `None` is a runner that
/// never answered, `OK` a compile, javac's `ERROR` status its refusal of the sources, and anything
/// else a javac that ended without judging them.
pub(super) fn javac_outcome(module: &str, outcome: Option<String>) -> Result<(), ReferenceFailure> {
    match outcome {
        None => Err(ReferenceFailure::Harness(format!(
            "reference module {module}: javac unavailable"
        ))),
        Some(output) if output == "OK" => Ok(()),
        Some(output) if output.starts_with(JAVAC_SOURCE_ERROR) => {
            Err(ReferenceFailure::JavacRefused {
                module: module.to_string(),
                output,
            })
        }
        Some(output) => Err(ReferenceFailure::NoVerdict(format!(
            "reference module {module}: javac ended without a verdict\n{output}"
        ))),
    }
}

/// The failure cached in `cache`, with the marker that holds it, if one was recorded whole.
pub(super) fn load_failure(cache: &Path) -> Option<(&'static str, ReferenceFailure)> {
    FAILURE_MARKERS.into_iter().find_map(|marker| {
        let record = std::fs::read_to_string(cache.join(marker)).ok()?;
        Some((marker, parse_failure(marker, &record)?))
    })
}

fn parse_failure(marker: &str, record: &str) -> Option<ReferenceFailure> {
    match marker {
        REJECTED_MARKER => {
            let (module, diagnostics) = record.split_once('\n')?;
            Some(ReferenceFailure::Rejected {
                module: module.to_string(),
                diagnostics: diagnostics.to_string(),
            })
        }
        REFUSED_MARKER => {
            let (module, rest) = record.split_once('\n')?;
            let (code, diagnostics) = rest.split_once('\n')?;
            Some(ReferenceFailure::CommandLineRefused {
                module: module.to_string(),
                code: code.parse().ok()?,
                diagnostics: diagnostics.to_string(),
            })
        }
        JAVAC_REFUSED_MARKER => {
            let (module, output) = record.split_once('\n')?;
            Some(ReferenceFailure::JavacRefused {
                module: module.to_string(),
                output: output.to_string(),
            })
        }
        _ => None,
    }
}

/// Record `failure` in `cache` when it is a property of the case and its command line: a
/// rejection, a refused command line, or javac refusing the case's Java. Each is the same on every
/// run of the same inputs. An internal error or crash of kotlinc, a javac that ended without
/// judging the sources, and a harness failure stay uncached, so the next run observes them again.
pub(super) fn store_failure(cache: &Path, failure: &ReferenceFailure) {
    let (marker, record) = match failure {
        ReferenceFailure::Rejected {
            module,
            diagnostics,
        } => (REJECTED_MARKER, format!("{module}\n{diagnostics}")),
        ReferenceFailure::CommandLineRefused {
            module,
            code,
            diagnostics,
        } => (REFUSED_MARKER, format!("{module}\n{code}\n{diagnostics}")),
        ReferenceFailure::JavacRefused { module, output } => {
            (JAVAC_REFUSED_MARKER, format!("{module}\n{output}"))
        }
        ReferenceFailure::KotlincNoVerdict { .. }
        | ReferenceFailure::NoVerdict(_)
        | ReferenceFailure::Harness(_) => return,
    };
    remove_legacy_failure(cache);
    if std::fs::create_dir_all(cache).is_ok() {
        let _ = std::fs::write(cache.join(marker), record);
    }
}

/// Drop an entry an earlier layout recorded under a retired marker, so the result observed now can
/// take its place. No reader consults those markers, so removing it cannot race a reader.
pub(super) fn remove_legacy_failure(cache: &Path) {
    if RETIRED_FAILURE_MARKERS
        .into_iter()
        .any(|marker| cache.join(marker).is_file())
    {
        let _ = std::fs::remove_dir_all(cache);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANCHORED: &str =
        "/w/main/sources/kotlin/0/Case.kt:3:5: error: unresolved reference 'x'.\n";

    #[test]
    fn exit_one_with_a_source_anchored_error_is_a_rejection_with_its_complete_diagnostics() {
        let diagnostics = format!("warning: ATTENTION!\n{ANCHORED}");
        assert_eq!(
            kotlinc_outcome("main", Some((1, diagnostics.clone()))),
            Err(ReferenceFailure::Rejected {
                module: "main".to_string(),
                diagnostics,
            })
        );
    }

    #[test]
    fn exit_two_with_a_source_anchored_error_is_no_verdict() {
        let diagnostics = format!("{ANCHORED}exception: java.lang.IllegalStateException: boom\n");
        let failure = kotlinc_outcome("main", Some((2, diagnostics.clone())))
            .expect_err("an internal error is not a compile");
        assert_eq!(
            failure,
            ReferenceFailure::KotlincNoVerdict {
                module: "main".to_string(),
                code: 2,
                diagnostics,
            }
        );
        assert_eq!(
            failure.to_string(),
            "reference module main: exit code 2: /w/main/sources/kotlin/0/Case.kt:3:5: error: \
             unresolved reference 'x'."
        );
    }

    #[test]
    fn exit_one_with_only_a_positionless_error_is_a_command_line_refusal() {
        // A case whose own `// API_VERSION:` exceeds its language version: kotlinc refuses the
        // command line the case selects before it reads a source.
        let diagnostics =
            "error: -api-version (2.5) cannot be greater than -language-version (2.4).\n";
        let failure = kotlinc_outcome("main", Some((1, diagnostics.to_string())))
            .expect_err("a refused command line is not a compile");
        assert_eq!(
            failure,
            ReferenceFailure::CommandLineRefused {
                module: "main".to_string(),
                code: 1,
                diagnostics: diagnostics.to_string(),
            }
        );
        assert_eq!(
            refusals(diagnostics),
            ["-api-version (2.5) cannot be greater than -language-version (2.4)."]
        );
    }

    #[test]
    fn a_refusal_keeps_the_lines_that_list_its_offenders() {
        let diagnostics = "error: the following features cannot be disabled manually, because the \
                           version they first appeared in is no longer supported:\nFeatureA, FeatureB\n\
                           error: second\ninfo: use -help for more information\n";
        assert_eq!(
            refusals(diagnostics),
            [
                "the following features cannot be disabled manually, because the version they \
                 first appeared in is no longer supported:\nFeatureA, FeatureB",
                "second"
            ]
        );
    }

    #[test]
    fn exit_one_with_no_error_line_at_all_is_no_verdict() {
        let diagnostics = "warning: something happened\nexception: boom\n";
        assert_eq!(
            kotlinc_outcome("main", Some((1, diagnostics.to_string()))),
            Err(ReferenceFailure::KotlincNoVerdict {
                module: "main".to_string(),
                code: 1,
                diagnostics: diagnostics.to_string(),
            })
        );
    }

    #[test]
    fn a_missing_compiler_or_runner_is_a_harness_failure() {
        assert_eq!(
            kotlinc_outcome("main", None),
            Err(ReferenceFailure::Harness("kotlinc unavailable".to_string()))
        );
        assert_eq!(
            javac_outcome("main", None),
            Err(ReferenceFailure::Harness(
                "reference module main: javac unavailable".to_string()
            ))
        );
    }

    #[test]
    fn javac_s_error_status_is_its_refusal_and_any_other_failure_is_no_verdict() {
        let refused = "ERROR:javac:Main.java:1: error: ';' expected\n1 error\n";
        let failure = javac_outcome("main", Some(refused.to_string()))
            .expect_err("a refusal is not a compile");
        assert_eq!(
            failure,
            ReferenceFailure::JavacRefused {
                module: "main".to_string(),
                output: refused.to_string(),
            }
        );
        assert_eq!(
            failure.to_string(),
            format!("reference module main: javac rejected the Java sources\n{refused}")
        );
        for unjudged in [
            "ERROR:javac-status:3:java.lang.OutOfMemoryError: Java heap space\n",
            "ERROR:javac-status:4:An exception has occurred in the compiler\n",
            "ERROR:java.io.IOException: No space left on device",
        ] {
            assert_eq!(
                javac_outcome("main", Some(unjudged.to_string())),
                Err(ReferenceFailure::NoVerdict(format!(
                    "reference module main: javac ended without a verdict\n{unjudged}"
                )))
            );
        }
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "krusty_reference_verdict_{name}_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_rejection_is_cached_and_reads_back_whole() {
        let cache = scratch("rejection");
        let rejected = kotlinc_outcome("main", Some((1, ANCHORED.to_string()))).unwrap_err();
        store_failure(&cache, &rejected);
        assert_eq!(load_failure(&cache), Some(("REJECTED", rejected)));
        let _ = std::fs::remove_dir_all(&cache);
    }

    #[test]
    fn a_refused_command_line_is_cached_with_its_status_and_reads_back_whole() {
        let cache = scratch("refused");
        let diagnostics = "error: -api-version (2.5) cannot be greater than -language-version \
                           (2.4).\ninfo: use -help\n";
        let refused = kotlinc_outcome("lib", Some((1, diagnostics.to_string()))).unwrap_err();
        store_failure(&cache, &refused);
        assert_eq!(
            load_failure(&cache),
            Some((
                "REFUSED",
                ReferenceFailure::CommandLineRefused {
                    module: "lib".to_string(),
                    code: 1,
                    diagnostics: diagnostics.to_string(),
                }
            ))
        );
        let _ = std::fs::remove_dir_all(&cache);
    }

    #[test]
    fn a_javac_refusal_is_cached_and_reads_back_whole() {
        let cache = scratch("javac");
        let refusal = javac_outcome(
            "lib",
            Some("ERROR:javac:Main.java:1: error: ';' expected\n1 error\n".to_string()),
        )
        .unwrap_err();
        store_failure(&cache, &refusal);
        assert_eq!(
            load_failure(&cache),
            Some((
                "JAVAC_REFUSED",
                ReferenceFailure::JavacRefused {
                    module: "lib".to_string(),
                    output: "ERROR:javac:Main.java:1: error: ';' expected\n1 error\n".to_string(),
                }
            ))
        );
        let _ = std::fs::remove_dir_all(&cache);
    }

    #[test]
    fn a_javac_that_ended_without_judging_the_sources_is_never_cached() {
        let cache = scratch("javac_unjudged");
        for unjudged in [
            "ERROR:javac-status:3:java.lang.OutOfMemoryError: Java heap space\n",
            "ERROR:java.io.IOException: No space left on device",
        ] {
            store_failure(
                &cache,
                &javac_outcome("main", Some(unjudged.to_string())).unwrap_err(),
            );
            assert!(!cache.exists(), "{unjudged} must not be cached");
        }
    }

    #[test]
    fn an_internal_error_and_a_harness_failure_are_never_cached() {
        let cache = scratch("uncached");
        let internal = kotlinc_outcome("main", Some((2, ANCHORED.to_string()))).unwrap_err();
        store_failure(&cache, &internal);
        assert!(!cache.exists(), "an exit-2 observation must not be cached");
        store_failure(&cache, &kotlinc_outcome("main", None).unwrap_err());
        store_failure(&cache, &javac_outcome("main", None).unwrap_err());
        assert!(
            !cache.exists(),
            "an unobserved reference must not be cached"
        );
        assert_eq!(load_failure(&cache), None);
    }

    #[test]
    fn a_refusal_record_without_a_status_is_not_a_verdict() {
        let cache = scratch("truncated");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("REFUSED"), "main\nerror: x\n").unwrap();
        assert_eq!(load_failure(&cache), None);
        let _ = std::fs::remove_dir_all(&cache);
    }

    #[test]
    fn an_entry_under_a_retired_marker_is_not_a_verdict_and_is_removed() {
        for marker in ["FAILED", "NO_VERDICT"] {
            let cache = scratch(&format!("retired-{marker}"));
            std::fs::create_dir_all(&cache).unwrap();
            std::fs::write(
                cache.join(marker),
                "reference module main: /w/Case.kt:1:1: error: x",
            )
            .unwrap();
            assert_eq!(load_failure(&cache), None, "{marker}");
            remove_legacy_failure(&cache);
            assert!(!cache.exists(), "{marker}");
        }
    }
}
