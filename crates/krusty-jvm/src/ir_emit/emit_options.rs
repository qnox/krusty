//! Invocation-owned JVM emission settings.

use super::{InnerClassResolver, JvmDefaultMode, LambdaModes, WhenExpressionMode};

/// kotlinc's `-Xstring-concat`. The default is `indy-with-constants` from JVM 9 on, where the
/// `StringConcatFactory` bootstrap exists, and `inline` below it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StringConcatMode {
    /// Build with `StringBuilder`, whatever the JVM target.
    Inline,
    /// `invokedynamic makeConcatWithConstants`, literal text in the recipe.
    #[default]
    IndyWithConstants,
    /// `invokedynamic makeConcat`: every part, literals included, is a call argument.
    Indy,
}

/// The expression strategies a body is emitted with, resolved once for its class-file target.
#[derive(Clone, Copy)]
pub(super) struct ExpressionModes {
    /// `-Xstring-concat=inline`: build string concatenations with `StringBuilder` at every target.
    pub(super) string_concat: StringConcatMode,
    /// `-Xwhen-expressions`: dispatch type tests through `SwitchBootstraps.typeSwitch`.
    pub(super) type_switches: bool,
}

/// Per-file emission configuration passed explicitly down the emit callgraph and stamped onto every
/// `ClassWriter` so synthetic serializer/companion/DefaultImpls classes inherit it too. The
/// `Default` is v52 with no `SourceFile`; shipping paths build their options through
/// [`crate::backend::shipping_emit_options`].
#[derive(Clone)]
pub struct EmitOptions {
    /// Class-file major version to emit (default v52; `-jvm-target 25` ⇒ v69).
    pub class_major: Option<u16>,
    /// `-Xjvm-enable-preview`: mark every class as compiled with preview features.
    pub enable_preview: bool,
    /// Source-file simple name for the `SourceFile` attribute (e.g. `Foo.kt`); `None` ⇒ no attribute.
    pub source_file: Option<String>,
    /// `-module-name` recorded in each class's `@Metadata`; `None` matches kotlinc's default `main`.
    pub module_name: Option<String>,
    /// Emit computed `@kotlin.Metadata` for supported class shapes.
    pub emit_class_metadata: bool,
    /// `-jvm-default`: the JVM shape of interface members with bodies.
    pub jvm_default: JvmDefaultMode,
    /// Emit `Intrinsics.checkNotNullParameter` guards (`-Xno-param-assertions` clears this).
    pub param_assertions: bool,
    /// Mirror `AnnotationTarget.TYPE` / `AnnotationTarget.TYPE_PARAMETER` into `@java.lang.annotation.Target`
    /// as `ElementType.TYPE_USE` / `ElementType.TYPE_PARAMETER`. Disabled when compiling without
    /// JDK 8+ (`java/lang/invoke/LambdaMetafactory` absent) or under `-Xno-new-java-annotation-targets`.
    pub new_java_annotation_targets: bool,
    /// Independent `-Xlambdas` / `-Xsam-conversions` strategies for this invocation.
    pub lambda_modes: LambdaModes,
    pub inner_class_resolver: Option<InnerClassResolver>,
    /// The file's value classes, for the redundant-boxing pass; the emitter fills it per file.
    pub(crate) value_classes:
        std::rc::Rc<krusty::jvm::bytecode_passes::redundant_boxing::ValueClassDescriptors>,
    /// The quirks of the kotlinc release whose optimizer the bytecode passes reproduce: the
    /// emitted file's reference profile, which the emitter fills per file.
    pub(crate) optimizer_quirks: Option<krusty::kotlin_version::ReferenceProfile>,
    /// `-java-parameters`: name each declared parameter in a `MethodParameters` attribute.
    pub java_parameters: bool,
    /// `-Xstring-concat`: how a multi-part string is built.
    pub string_concat: StringConcatMode,
    pub when_expressions: WhenExpressionMode,
    /// `-Xuse-inline-scopes-numbers`: name inlined locals by their inline scope's number.
    pub inline_scopes_numbers: bool,
    /// `-language-version X.Y`: the `@kotlin.Metadata` and `.kotlin_module` version stamp.
    pub metadata_version: Option<[i32; 3]>,
    /// Whether language settings enable declaration annotation records in Kotlin metadata.
    pub annotations_in_metadata: bool,
    /// Whether emitted Kotlin metadata carries kotlinc's pre-release flag.
    pub pre_release_metadata: bool,
    /// The compilation's plugins, asked for their class metadata extensions as each record is
    /// written.
    pub(crate) plugins: std::rc::Rc<krusty::plugins::PluginHost>,
    /// The public facade's internal name when the file is a `@file:JvmMultifileClass` part: the
    /// file class is the part, and its non-private members are invoked through the facade.
    pub(crate) multifile_facade: Option<String>,
}

/// The `mv` written without `-language-version`: kotlinc's default-language-version stamp.
pub const DEFAULT_METADATA_VERSION: [i32; 3] = [2, 4, 0];

impl EmitOptions {
    pub fn metadata_version(&self) -> [i32; 3] {
        self.metadata_version.unwrap_or(DEFAULT_METADATA_VERSION)
    }

    pub(crate) fn annotation_defaults_in_metadata(&self) -> bool {
        krusty::metadata::annotation_defaults::supported(self.metadata_version())
    }

    pub fn metadata_stamp(&self) -> krusty::jvm::classfile::MetadataStamp {
        krusty::jvm::classfile::MetadataStamp {
            version: self.metadata_version(),
            pre_release: self.pre_release_metadata,
        }
    }

    pub fn with_pre_release_metadata(mut self, pre_release: bool) -> Self {
        self.pre_release_metadata = pre_release;
        self
    }

    pub fn with_metadata_version(mut self, version: Option<[i32; 3]>) -> Self {
        self.metadata_version = version;
        self
    }

    pub fn with_annotations_in_metadata(mut self, enabled: bool) -> Self {
        self.annotations_in_metadata = enabled;
        self
    }

    pub fn with_jvm_default(mut self, mode: JvmDefaultMode) -> Self {
        self.jvm_default = mode;
        self
    }

    pub fn with_java_parameters(mut self, enabled: bool) -> Self {
        self.java_parameters = enabled;
        self
    }

    pub fn with_lambda_modes(mut self, modes: LambdaModes) -> Self {
        self.lambda_modes = modes;
        self
    }

    pub fn with_when_expressions(mut self, mode: WhenExpressionMode) -> Self {
        self.when_expressions = mode;
        self
    }

    pub fn with_string_concat(mut self, mode: StringConcatMode) -> Self {
        self.string_concat = mode;
        self
    }

    pub fn with_inline_scopes_numbers(mut self, enabled: bool) -> Self {
        self.inline_scopes_numbers = enabled;
        self
    }

    /// `-Xno-param-assertions` passes `false`.
    pub fn with_param_assertions(mut self, enabled: bool) -> Self {
        self.param_assertions = enabled;
        self
    }

    /// `-Xno-new-java-annotation-targets` (or a pre-JDK-8 classpath) passes `false`.
    pub fn with_new_java_annotation_targets(mut self, enabled: bool) -> Self {
        self.new_java_annotation_targets = enabled;
        self
    }
}

impl EmitOptions {
    /// Mark every class as compiled with preview features (`-Xjvm-enable-preview`).
    pub fn with_enable_preview(mut self, enabled: bool) -> Self {
        self.enable_preview = enabled;
        self
    }
}

impl Default for EmitOptions {
    fn default() -> Self {
        Self {
            class_major: None,
            enable_preview: false,
            source_file: None,
            module_name: None,
            emit_class_metadata: true,
            jvm_default: JvmDefaultMode::Enable,
            param_assertions: true,
            new_java_annotation_targets: true,
            java_parameters: false,
            string_concat: StringConcatMode::default(),
            when_expressions: WhenExpressionMode::default(),
            inline_scopes_numbers: false,
            lambda_modes: LambdaModes::default(),
            inner_class_resolver: None,
            value_classes: std::rc::Rc::default(),
            optimizer_quirks: None,
            metadata_version: None,
            annotations_in_metadata: true,
            pre_release_metadata: false,
            plugins: std::rc::Rc::default(),
            multifile_facade: None,
        }
    }
}

#[cfg(test)]
mod annotation_default_tests {
    use super::EmitOptions;

    #[test]
    fn annotation_default_payload_uses_the_metadata_override_independently_of_annotations() {
        for annotations in [false, true] {
            for (version, expected) in [([2, 1, 0], false), ([2, 2, 0], true)] {
                let options = EmitOptions::default()
                    .with_metadata_version(Some(version))
                    .with_annotations_in_metadata(annotations);
                assert_eq!(options.annotation_defaults_in_metadata(), expected);
            }
        }
    }
}
