//! The decoded `.kotlin_builtins` member record a builtins file retains.

use crate::libraries::GenericSig;

/// A decoded `.kotlin_builtins` member's non-derivable, unerased declaration signature. It retains
/// formals, type parameters and type arguments so returns can bind against receiver arguments; no
/// JVM `Signature` string exists for this declaration.
///
/// This is not a `LibraryMember`; [`super::Classpath::builtin_members_name`] joins erasure and classpath facts.
pub(super) struct BuiltinMember {
    pub(super) name: String,
    pub(super) generic_sig: GenericSig,
    /// The descriptor `generic_sig` erases to, formed once at decode: every supertype walk that
    /// pairs a member with a realization compares against it.
    pub(super) descriptor: String,
    pub(super) is_property: bool,
    pub(super) is_var: bool,
    pub(super) is_operator: bool,
    pub(super) is_infix: bool,
    pub(super) is_abstract: bool,
    pub(super) modality: crate::metadata::semantic::KotlinModality,
    pub(super) visibility: crate::types::Visibility,
    pub(super) return_value_status: crate::types::ReturnValueStatus,
    pub(super) ret_nullable: bool,
    pub(super) annotations: Vec<crate::types::TypeName>,
    pub(super) annotation_applications: Vec<crate::metadata::semantic::AnnotationApplication>,
    pub(super) param_names: Vec<String>,
    pub(super) param_defaults: Vec<bool>,
    pub(super) vararg: Option<usize>,
}
