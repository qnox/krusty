//! What a C compiler supplies before the C library's headers: the target's predefined macros and
//! the freestanding headers (`stddef.h`, `stdarg.h`, `limits.h`, …). krusty carries both inside
//! the compiler, per target, so reading a library's headers needs no C compiler installed.
//!
//! The predefined macros are clang's for the target at `-std=gnu11`, which is what Kotlin/Native's
//! cinterop parses headers with, so a header's conditional code takes the same branches here.

use super::preprocessor::{IncludeDir, PreprocessError, Preprocessor};
use crate::{Arch, NativeTarget, Os};

/// The freestanding headers. `stddef.h`, `stdarg.h`, `limits.h`, `stdint.h`, `inttypes.h`,
/// `stdatomic.h` and the `__stddef_*`/`__stdarg_*` pieces are the clang resource headers of the
/// LLVM bundled with Kotlin/Native, byte for byte (Apache-2.0 with LLVM exception, notices kept in
/// each file). A header Kotlin/Native's cinterop records by content hash must hash the same here.
/// They match upstream LLVM 21 except `stddef.h`, which has a musl branch upstream lacks, so
/// refresh them from the Kotlin/Native distribution, not from upstream. The rest are krusty's own,
/// written against the predefined macros rather than any one target.
const HEADERS: &[(&str, &str)] = &[
    (
        "__stdarg___gnuc_va_list.h",
        include_str!("include/__stdarg___gnuc_va_list.h"),
    ),
    (
        "__stddef_header_macro.h",
        include_str!("include/__stddef_header_macro.h"),
    ),
    (
        "__stddef_max_align_t.h",
        include_str!("include/__stddef_max_align_t.h"),
    ),
    ("__stddef_null.h", include_str!("include/__stddef_null.h")),
    (
        "__stddef_offsetof.h",
        include_str!("include/__stddef_offsetof.h"),
    ),
    (
        "__stddef_ptrdiff_t.h",
        include_str!("include/__stddef_ptrdiff_t.h"),
    ),
    (
        "__stddef_size_t.h",
        include_str!("include/__stddef_size_t.h"),
    ),
    (
        "__stddef_wchar_t.h",
        include_str!("include/__stddef_wchar_t.h"),
    ),
    (
        "__stddef_wint_t.h",
        include_str!("include/__stddef_wint_t.h"),
    ),
    ("float.h", include_str!("include/float.h")),
    ("inttypes.h", include_str!("include/inttypes.h")),
    ("iso646.h", include_str!("include/iso646.h")),
    ("limits.h", include_str!("include/limits.h")),
    ("stdalign.h", include_str!("include/stdalign.h")),
    ("stdarg.h", include_str!("include/stdarg.h")),
    ("stdatomic.h", include_str!("include/stdatomic.h")),
    ("stdbool.h", include_str!("include/stdbool.h")),
    ("stddef.h", include_str!("include/stddef.h")),
    ("stdint.h", include_str!("include/stdint.h")),
    ("stdnoreturn.h", include_str!("include/stdnoreturn.h")),
];

fn predefined_macros(target: NativeTarget) -> &'static str {
    match (target.os, target.arch) {
        (Os::Linux, Arch::X86_64) => include_str!("predefined/x86_64-unknown-linux-gnu.h"),
        (Os::Linux, Arch::Aarch64) => include_str!("predefined/aarch64-unknown-linux-gnu.h"),
        (Os::Linux, Arch::Riscv64) => include_str!("predefined/riscv64-unknown-linux-gnu.h"),
        (Os::Windows, _) => include_str!("predefined/x86_64-pc-windows-msvc.h"),
        (Os::MacOs, _) => include_str!("predefined/aarch64-apple-darwin.h"),
    }
}

/// A preprocessor for `target`: its predefined macros, then the compiler's headers ahead of the
/// C library's directories (`system_dirs`), as a C compiler searches them.
pub(super) fn preprocessor_for(
    target: NativeTarget,
    user_dirs: Vec<IncludeDir>,
    system_dirs: Vec<IncludeDir>,
) -> Result<Preprocessor, PreprocessError> {
    let mut dirs = user_dirs;
    dirs.push(IncludeDir::Builtin(HEADERS));
    dirs.extend(system_dirs);
    let mut preprocessor = Preprocessor::new(dirs);
    preprocessor.predefine(predefined_macros(target))?;
    Ok(preprocessor)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expand(target: NativeTarget, source: &str) -> String {
        let mut preprocessor =
            preprocessor_for(target, Vec::new(), Vec::new()).expect("predefines");
        let tokens = preprocessor.run("t.h", source).expect("preprocesses");
        tokens
            .iter()
            .map(|token| &*token.text)
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn every_target_predefines_its_own_data_model() {
        let source = "__SIZEOF_LONG__ __SIZEOF_POINTER__ __CHAR_UNSIGNED__ __x86_64__ __aarch64__";
        assert_eq!(
            expand(NativeTarget::new(Arch::X86_64, Os::Linux), source),
            "8 8 __CHAR_UNSIGNED__ 1 __aarch64__"
        );
        assert_eq!(
            expand(NativeTarget::new(Arch::Aarch64, Os::Linux), source),
            "8 8 1 __x86_64__ 1"
        );
        let source = "__SIZEOF_LONG__ __SIZEOF_POINTER__ _WIN64 __APPLE__";
        assert_eq!(
            expand(NativeTarget::new(Arch::X86_64, Os::Windows), source),
            "4 8 1 __APPLE__"
        );
        assert_eq!(
            expand(NativeTarget::new(Arch::Aarch64, Os::MacOs), source),
            "8 8 _WIN64 1"
        );
    }

    #[test]
    fn every_target_evaluates_floating_expressions_in_their_own_type() {
        // glibc chooses `float_t` by this builtin, which clang's `-dM` output leaves out.
        for target in NativeTarget::ALL {
            assert_eq!(expand(*target, "__FLT_EVAL_METHOD__"), "0", "{target}");
        }
    }

    #[test]
    fn the_freestanding_headers_define_their_names_from_the_target() {
        let source = "#include <stddef.h>\n#include <limits.h>\n#include <stdbool.h>\n\
                      size_t; INT_MAX CHAR_MIN bool";
        assert_eq!(
            expand(NativeTarget::new(Arch::Aarch64, Os::Linux), source),
            "typedef long int ptrdiff_t ; typedef long unsigned int size_t ; typedef unsigned int wchar_t ; \
             typedef struct { long long __clang_max_align_nonce1 __attribute__ ( ( __aligned__ ( \
             __alignof__ ( long long ) ) ) ) ; long double __clang_max_align_nonce2 __attribute__ \
             ( ( __aligned__ ( __alignof__ ( long double ) ) ) ) ; } max_align_t ; size_t ; \
             2147483647 0 _Bool"
        );
    }
}
