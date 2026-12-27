//! The runtime's `iconv` against the host C library's, case by case.
//!
//! PLATFORM-SPECIFIC: `iconv` is a C library function of the target; the runtime serves it for a
//! static program with no C library, and glibc's own answers are the oracle. The runtime source is
//! built on the host beside glibc, its names prefixed `kt_`, by a header that stands in for the
//! freestanding one.

use std::path::Path;
use std::process::Command;

use super::common;

#[test]
fn iconv_answers_as_glibc_does_over_every_charset_pair_and_buffer_size() {
    let Some(compiler) = super::interop::c_compiler() else {
        return;
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let scratch = common::scratch_dir().expect("scratch directory");
    let program = scratch.join("iconv_differential");
    // Only the runtime's unit gets the `kt_` names; the harness calls glibc's under their own.
    let object = scratch.join("krusty_posix_iconv.o");
    let compiled = Command::new(&compiler)
        .args([
            "-std=gnu11",
            "-O1",
            "-Diconv_open=kt_iconv_open",
            "-Diconv_close=kt_iconv_close",
            "-Diconv=kt_iconv",
            "-c",
            "-I",
        ])
        .arg(root.join("tests/fixtures/native_runtime/host_shim"))
        .arg("-o")
        .arg(&object)
        .arg(root.join("crates/krusty-native/runtime/krusty_posix_iconv.c"))
        .output()
        .expect("run the C compiler");
    assert_eq!(
        (
            compiled.status.code(),
            String::from_utf8_lossy(&compiled.stderr).into_owned()
        ),
        (Some(0), String::new()),
        "the runtime's unit builds on the host"
    );
    let built = Command::new(&compiler)
        .args(["-std=gnu11", "-O1", "-o"])
        .arg(&program)
        .arg(root.join("tests/fixtures/native_runtime/iconv_differential.c"))
        .arg(&object)
        .output()
        .expect("run the C compiler");
    assert_eq!(
        (
            built.status.code(),
            String::from_utf8_lossy(&built.stderr).into_owned()
        ),
        (Some(0), String::new()),
        "the harness builds"
    );
    let run = Command::new(&program).output().expect("run the harness");
    assert_eq!(
        (
            run.status.code(),
            String::from_utf8_lossy(&run.stdout).into_owned()
        ),
        (Some(0), "cases=26236 different=0\n".to_string()),
        "the runtime's iconv matches glibc's"
    );
}
