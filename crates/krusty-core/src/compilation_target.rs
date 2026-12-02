//! The platform a compilation is for, as far as Kotlin source semantics depend on it.
//!
//! Every analysis request names one, and the backend that consumes the checked program must be
//! for the same one. It is separate from the semantic platform that supplies library declarations:
//! a Native build can still resolve against JVM-shaped library declarations, but its source is
//! checked under Native rules.

/// The platform whose Kotlin rules a source set is checked under.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompilationTarget {
    Jvm,
    Js,
    WasmJs,
    WasmWasi,
    Native,
}

impl CompilationTarget {
    /// Whether a `value class` is inline only with `@JvmInline`. Kotlin/JVM asks for the annotation;
    /// JS, both Wasm targets and Native read a single-field `value class` as inline from the keyword
    /// alone, as kotlinc-js, kotlinc-wasm and kotlinc-native do.
    pub const fn inline_value_classes_require_jvm_inline(self) -> bool {
        match self {
            Self::Jvm => true,
            Self::Js | Self::WasmJs | Self::WasmWasi | Self::Native => false,
        }
    }

    /// Whether constant folding renders a `Float` or `Double` constant as text. kotlinc on the JVM
    /// and kotlinc-native fold `"${1e-5}"` in a body to the JVM's `1.0E-5`. kotlinc-js and
    /// kotlinc-wasm leave the text of a floating-point value to the runtime's `toString`, which
    /// prints `0.00001`; only a `const val` initializer, which the frontend evaluates, folds it
    /// there as on the JVM.
    pub const fn folds_floating_point_text(self) -> bool {
        match self {
            Self::Jvm | Self::Native => true,
            Self::Js | Self::WasmJs | Self::WasmWasi => false,
        }
    }
}
