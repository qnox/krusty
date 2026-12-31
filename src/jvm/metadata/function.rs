//! A metadata function. Context parameters, `@OnlyInputTypes` formals, a strict-equality bound,
//! and realization deprecation are absent on almost every declaration, so the common record keeps
//! one pointer and allocates that side record only when one of those facts is present.

use std::sync::Arc;

use crate::fir::ResolvedParameterIdentity;
use crate::language_version::LanguageVersion;
use crate::libraries::{CallSig, GenericSig};
use crate::types::{ContextParameterKind, ReturnValueStatus, Ty, TypeName, Visibility};

use super::{MetaValueParam, ParsedFunction};

/// A function decoded from a `Class`/`Package` `@Metadata` message — the *metadata-truth* signature
/// kotlinc resolves against (`JvmProtoBufUtil.getJvmMethodSignature`): the Kotlin name, the JVM method
/// name + descriptor (from the `method_signature` extension when present), Kotlin visibility/`inline`/
/// `suspend`/`operator`, and the extension-receiver class. For an `inline` function the bytecode is
/// `private`/synthetic, so these flags differ from the access flags — metadata is primary, bytecode is
/// fallback.
#[derive(krusty_core::canonical::Canonical, Clone, Debug)]
pub struct MetaFn {
    pub kotlin_name: String,
    pub jvm_name: String,
    /// The JVM descriptor from the `method_signature` extension; `None` when metadata omits it (the
    /// caller may then fall back to a bytecode method of the same name, or compute it from proto types).
    pub jvm_desc: Option<&'static str>,
    pub visibility: Visibility,
    /// Bit-packed `is_inline`/`is_suspend`/`is_extension`/`is_operator`/`ret_nullable` (read via the
    /// accessors below).
    /// `is_extension` — whether this is an EXTENSION (a receiver of any kind, class or
    /// type parameter) vs a true top-level function; lets the classpath ext index avoid mis-indexing a
    /// top-level generic as an extension on its first parameter's type. `ret_nullable` — whether the
    /// Kotlin return type is nullable (`T?`, `Type.nullable`); the JVM descriptor/`Signature` erase this,
    /// only `@Metadata` carries it, and it drives the elvis null-check for a nullable-returning scope fn.
    pub flags: MfnFlags,
    /// Extension-receiver Kotlin class name (`kotlin/Result` for `Result.getOrThrow`), if any. `None` for a
    /// top-level fn AND for an extension on a type PARAMETER — use [`MetaFn::is_extension`] to disambiguate.
    pub receiver_class: Option<TypeName>,
    /// The Kotlin return-type class name (`kotlin/UInt` for `UInt.coerceAtMost`), if it is a class type.
    pub ret_class: Option<TypeName>,
    /// SOURCE value parameters in declaration order. The LENGTH is the source arity: it excludes
    /// synthetic JVM descriptor params such as suspend `Continuation` or Compose `Composer`/masks.
    pub value_params: Vec<MetaValueParam>,
    /// The metadata-primary generic signature (type parameters + parameter/return gsig nodes), decoded
    /// straight from `@Metadata` rather than the JVM `Signature` attribute — a JVM-agnostic, Kotlin-faithful
    /// source (nullability, variance, Kotlin type identities). `None` when the return type won't decode.
    pub generic_sig: Option<GenericSig>,
    /// The function's declared contract (`Function.contract`, field 32), decoded into the shared
    /// contract IR — the effects the checker applies at call sites (`returns(…) implies …`,
    /// `callsInPlace`). `None` when the function declares no contract.
    pub contract: Option<Arc<crate::contracts::Contract>>,
    pub return_value_status: ReturnValueStatus,
    /// Annotation class identities declared on this function (from `Function.annotation`).
    /// The decoder keeps these as interned `TypeName`s so consumers — overload resolution,
    /// deprecation handling, etc. — can check for the annotations they care about without the
    /// metadata layer hard-coding any one annotation's semantics.
    pub annotations: Vec<TypeName>,
    extras: Option<Box<FunctionExtras>>,
}

/// Bit-packed boolean flags for a [`MetaFn`].
#[derive(krusty_core::canonical::Canonical, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MfnFlags(u16);

impl MfnFlags {
    const IS_INLINE: u16 = 1 << 0;
    const IS_SUSPEND: u16 = 1 << 1;
    const IS_EXTENSION: u16 = 1 << 2;
    const RET_NULLABLE: u16 = 1 << 3;
    const IS_OPERATOR: u16 = 1 << 4;
    const IS_INFIX: u16 = 1 << 5;
    const HAS_REIFIED_TYPE_PARAMS: u16 = 1 << 6;
    const DEPRECATED_HIDDEN: u16 = 1 << 7;
    const IS_ABSTRACT: u16 = 1 << 8;
    const IS_FINAL: u16 = 1 << 9;
    const IS_COMPANION_BLOCK_MEMBER: u16 = 1 << 10;
    const IS_SYNTHESIZED: u16 = 1 << 11;
    const ANNOTATIONS_ON_REALIZATION: u16 = 1 << 12;
    const IS_COMPANION_EXTENSION: u16 = 1 << 13;

    #[inline]
    const fn with(mut self, mask: u16, on: bool) -> Self {
        if on {
            self.0 |= mask;
        } else {
            self.0 &= !mask;
        }
        self
    }
    #[inline]
    const fn has(self, mask: u16) -> bool {
        self.0 & mask != 0
    }

    #[inline]
    pub const fn with_is_inline(self, on: bool) -> Self {
        self.with(Self::IS_INLINE, on)
    }
    #[inline]
    pub const fn with_is_suspend(self, on: bool) -> Self {
        self.with(Self::IS_SUSPEND, on)
    }
    #[inline]
    pub const fn with_is_extension(self, on: bool) -> Self {
        self.with(Self::IS_EXTENSION, on)
    }
    #[inline]
    pub const fn with_ret_nullable(self, on: bool) -> Self {
        self.with(Self::RET_NULLABLE, on)
    }
    #[inline]
    pub const fn with_is_operator(self, on: bool) -> Self {
        self.with(Self::IS_OPERATOR, on)
    }
    #[inline]
    pub const fn with_is_infix(self, on: bool) -> Self {
        self.with(Self::IS_INFIX, on)
    }
    #[inline]
    pub const fn with_has_reified_type_params(self, on: bool) -> Self {
        self.with(Self::HAS_REIFIED_TYPE_PARAMS, on)
    }
    #[inline]
    pub const fn with_deprecated_hidden(self, on: bool) -> Self {
        self.with(Self::DEPRECATED_HIDDEN, on)
    }
    #[inline]
    pub const fn with_is_abstract(self, on: bool) -> Self {
        self.with(Self::IS_ABSTRACT, on)
    }
    #[inline]
    pub const fn with_is_final(self, on: bool) -> Self {
        self.with(Self::IS_FINAL, on)
    }
    #[inline]
    pub const fn with_is_companion_block_member(self, on: bool) -> Self {
        self.with(Self::IS_COMPANION_BLOCK_MEMBER, on)
    }
    #[inline]
    pub const fn with_is_companion_extension(self, on: bool) -> Self {
        self.with(Self::IS_COMPANION_EXTENSION, on)
    }
    #[inline]
    pub const fn with_is_synthesized(self, on: bool) -> Self {
        self.with(Self::IS_SYNTHESIZED, on)
    }
    /// `HAS_ANNOTATIONS` is set while metadata records no `Function.annotation`: the external
    /// payload shape of a library compiled without `AnnotationsInMetadata`, whose annotations live
    /// only on the realization method.
    #[inline]
    pub const fn with_annotations_on_realization(self, on: bool) -> Self {
        self.with(Self::ANNOTATIONS_ON_REALIZATION, on)
    }
}

/// Facts present on a small minority of metadata functions.
#[derive(krusty_core::canonical::Canonical, Clone, Debug, Default)]
struct FunctionExtras {
    /// Leading context parameters. Named context parameters retain the same metadata shape as ordinary
    /// value parameters; legacy unnamed context receivers have an empty name.
    context_params: Vec<MetaValueParam>,
    /// Typed context roles decoded at the metadata boundary. Consumers never inspect the encoded
    /// empty/`<unused var>` spellings to distinguish legacy, anonymous, and named contexts.
    context_parameter_kinds: Vec<ContextParameterKind>,
    /// Function formals carrying Kotlin's internal `@OnlyInputTypes` inference policy.
    only_input_type_formals: Vec<String>,
    /// Declaration type parameters carrying Kotlin's `reified` modifier, in generic-signature
    /// order. Keeping the complete bitmap preserves mixed ordinary/reified declarations.
    reified_type_parameter_ordinals: Vec<u32>,
    /// Compiler-known strict-equality parameter refinement decoded from fields 9/10.
    equality_bound: Option<Ty>,
    /// The typealias the declared return type was spelled through (`fun f(): Names`).
    ret_alias: Option<crate::libraries::DeclaredResultAlias>,
    /// `@SinceKotlin` version. A callable newer than the compilation's API level is not a candidate.
    since_kotlin: Option<LanguageVersion>,
    /// `@DeprecatedSinceKotlin(hiddenSince)` version. The declaration is no longer a candidate at
    /// or above this API level.
    hidden_since: Option<LanguageVersion>,
    /// The deprecation the realization method states, stamped after decode beside the
    /// `deprecated_hidden` flag.
    deprecation: Option<Box<crate::types::DeclaredDeprecation>>,
    /// The annotations as typed applications: those recorded in metadata, or, for a library
    /// compiled without `AnnotationsInMetadata`, those its realization method states.
    annotation_applications: Vec<crate::types::ResolvedAnnotation>,
}

/// The decoded function before its rare facts are packed into [`FunctionExtras`].
pub(super) struct DecodedFunction {
    pub kotlin_name: String,
    pub jvm_name: String,
    pub jvm_desc: Option<&'static str>,
    pub visibility: Visibility,
    pub flags: MfnFlags,
    pub receiver_class: Option<TypeName>,
    pub ret_class: Option<TypeName>,
    pub ret_alias: Option<crate::libraries::DeclaredResultAlias>,
    pub value_params: Vec<MetaValueParam>,
    pub generic_sig: Option<GenericSig>,
    pub contract: Option<Arc<crate::contracts::Contract>>,
    pub equality_bound: Option<Ty>,
    pub return_value_status: ReturnValueStatus,
    pub only_input_type_formals: Vec<String>,
    pub reified_type_parameter_ordinals: Vec<u32>,
    pub context_params: Vec<MetaValueParam>,
    pub context_parameter_kinds: Vec<ContextParameterKind>,
    pub annotations: Vec<TypeName>,
    pub annotation_applications: Vec<crate::types::ResolvedAnnotation>,
    pub since_kotlin: Option<LanguageVersion>,
    pub hidden_since: Option<LanguageVersion>,
}

/// The extras a function carries, or `None` when every one of them is empty, so a plain function
/// pays for no allocation.
fn pack_extras(extras: FunctionExtras) -> Option<Box<FunctionExtras>> {
    let empty = extras.context_params.is_empty()
        && extras.context_parameter_kinds.is_empty()
        && extras.only_input_type_formals.is_empty()
        && extras.reified_type_parameter_ordinals.is_empty()
        && extras.equality_bound.is_none()
        && extras.ret_alias.is_none()
        && extras.since_kotlin.is_none()
        && extras.hidden_since.is_none()
        && extras.deprecation.is_none()
        && extras.annotation_applications.is_empty();
    (!empty).then(|| Box::new(extras))
}

impl MetaFn {
    pub(super) fn from_decoded(decoded: DecodedFunction) -> Self {
        Self {
            kotlin_name: decoded.kotlin_name,
            jvm_name: decoded.jvm_name,
            jvm_desc: decoded.jvm_desc,
            visibility: decoded.visibility,
            flags: decoded.flags,
            receiver_class: decoded.receiver_class,
            ret_class: decoded.ret_class,
            value_params: decoded.value_params,
            generic_sig: decoded.generic_sig,
            contract: decoded.contract,
            return_value_status: decoded.return_value_status,
            annotations: decoded.annotations,
            extras: pack_extras(FunctionExtras {
                context_params: decoded.context_params,
                context_parameter_kinds: decoded.context_parameter_kinds,
                only_input_type_formals: decoded.only_input_type_formals,
                reified_type_parameter_ordinals: decoded.reified_type_parameter_ordinals,
                equality_bound: decoded.equality_bound,
                ret_alias: decoded.ret_alias,
                since_kotlin: decoded.since_kotlin,
                hidden_since: decoded.hidden_since,
                deprecation: None,
                annotation_applications: decoded.annotation_applications,
            }),
        }
    }

    #[inline]
    pub fn is_public(&self) -> bool {
        self.visibility == Visibility::Public
    }
    #[inline]
    pub fn is_inline(&self) -> bool {
        self.flags.has(MfnFlags::IS_INLINE)
    }
    #[inline]
    pub fn is_suspend(&self) -> bool {
        self.flags.has(MfnFlags::IS_SUSPEND)
    }
    #[inline]
    pub fn is_abstract(&self) -> bool {
        self.flags.has(MfnFlags::IS_ABSTRACT)
    }
    #[inline]
    pub fn is_final(&self) -> bool {
        self.flags.has(MfnFlags::IS_FINAL)
    }
    #[inline]
    pub fn is_extension(&self) -> bool {
        self.flags.has(MfnFlags::IS_EXTENSION)
    }
    #[inline]
    pub fn is_operator(&self) -> bool {
        self.flags.has(MfnFlags::IS_OPERATOR)
    }
    #[inline]
    pub fn is_infix(&self) -> bool {
        self.flags.has(MfnFlags::IS_INFIX)
    }
    #[inline]
    pub fn has_reified_type_params(&self) -> bool {
        self.flags.has(MfnFlags::HAS_REIFIED_TYPE_PARAMS)
    }
    /// A `companion { … }` block member: a static member of the class that declares the block, called
    /// through the classifier with no receiver.
    #[inline]
    pub fn is_companion_block_member(&self) -> bool {
        self.flags.has(MfnFlags::IS_COMPANION_BLOCK_MEMBER)
    }
    /// A written `companion fun C.name`: a static of its package facade with no receiver parameter,
    /// named through `receiver_class` (`C`) with no value operand.
    #[inline]
    pub fn is_companion_extension(&self) -> bool {
        self.flags.has(MfnFlags::IS_COMPANION_EXTENSION)
    }
    /// Kotlin metadata's exact `Function.flags.MEMBER_KIND == SYNTHESIZED` declaration fact.
    #[inline]
    pub fn is_synthesized(&self) -> bool {
        self.flags.has(MfnFlags::IS_SYNTHESIZED)
    }
    /// Whether this function's annotations live only on its realization method (see
    /// [`MfnFlags::with_annotations_on_realization`]).
    #[inline]
    pub(super) fn annotations_on_realization(&self) -> bool {
        self.flags.has(MfnFlags::ANNOTATIONS_ON_REALIZATION)
    }
    #[inline]
    pub fn ret_nullable(&self) -> bool {
        self.flags.has(MfnFlags::RET_NULLABLE)
    }
    /// `@Deprecated(level = HIDDEN)`: the declaration exists for binary compatibility only and
    /// kotlinc removes it from overload resolution entirely. Stamped from the realization
    /// method's `kotlin.Deprecated` annotation after metadata decode.
    #[inline]
    pub fn deprecated_hidden(&self) -> bool {
        self.flags.has(MfnFlags::DEPRECATED_HIDDEN)
    }

    /// The typealias this function's declared return type was spelled through, if any.
    pub fn ret_alias(&self) -> Option<crate::libraries::DeclaredResultAlias> {
        self.extras.as_ref().and_then(|extras| extras.ret_alias)
    }

    /// `@SinceKotlin` on this declaration. Absent means the callable is available at every API level.
    pub fn since_kotlin(&self) -> Option<LanguageVersion> {
        self.extras.as_ref().and_then(|extras| extras.since_kotlin)
    }

    /// API version at which `@DeprecatedSinceKotlin` removes this declaration from resolution.
    pub fn hidden_since(&self) -> Option<LanguageVersion> {
        self.extras.as_ref().and_then(|extras| extras.hidden_since)
    }

    /// Record the `hiddenSince` version a realization method states for a function whose
    /// metadata carries no annotations.
    pub(super) fn set_hidden_since(&mut self, hidden_since: Option<LanguageVersion>) {
        let Some(hidden_since) = hidden_since else {
            return;
        };
        self.extras
            .get_or_insert_with(|| Box::new(FunctionExtras::default()))
            .hidden_since = Some(hidden_since);
    }

    pub(in crate::jvm) fn annotation_applications(&self) -> &[crate::types::ResolvedAnnotation] {
        self.extras
            .as_ref()
            .map_or(&[], |extras| &extras.annotation_applications)
    }

    pub(super) fn set_annotation_applications(
        &mut self,
        applications: Vec<crate::types::ResolvedAnnotation>,
    ) {
        if applications.is_empty() && self.extras.is_none() {
            return;
        }
        self.extras
            .get_or_insert_with(|| Box::new(FunctionExtras::default()))
            .annotation_applications = applications;
    }

    pub(in crate::jvm) fn deprecation(&self) -> Option<&crate::types::DeclaredDeprecation> {
        self.extras
            .as_ref()
            .and_then(|extras| extras.deprecation.as_deref())
    }

    pub(super) fn set_deprecation(
        &mut self,
        deprecation: Option<Box<crate::types::DeclaredDeprecation>>,
    ) {
        let Some(deprecation) = deprecation else {
            return;
        };
        self.extras
            .get_or_insert_with(|| Box::new(FunctionExtras::default()))
            .deprecation = Some(deprecation);
    }

    pub fn context_params(&self) -> &[MetaValueParam] {
        match &self.extras {
            Some(extras) => extras.context_params.as_slice(),
            None => &[],
        }
    }

    pub fn context_parameter_kinds(&self) -> &[ContextParameterKind] {
        match &self.extras {
            Some(extras) => extras.context_parameter_kinds.as_slice(),
            None => &[],
        }
    }

    pub fn only_input_type_formals(&self) -> &[String] {
        match &self.extras {
            Some(extras) => extras.only_input_type_formals.as_slice(),
            None => &[],
        }
    }

    pub fn reified_type_parameter_ordinals(&self) -> &[u32] {
        match &self.extras {
            Some(extras) => extras.reified_type_parameter_ordinals.as_slice(),
            None => &[],
        }
    }

    pub fn equality_bound(&self) -> Option<Ty> {
        self.extras
            .as_ref()
            .and_then(|extras| extras.equality_bound)
    }

    pub fn context_count(&self) -> usize {
        self.context_params().len()
    }

    pub fn parameters(&self) -> impl Iterator<Item = &MetaValueParam> {
        self.context_params().iter().chain(&self.value_params)
    }

    pub fn member_call_sig(&self) -> CallSig {
        assert_eq!(
            self.context_params().len(),
            self.context_parameter_kinds().len(),
            "metadata functions must publish one typed role per context parameter"
        );
        let parameters: Vec<_> = self.parameters().collect();
        let (lambda_receivers, lambda_receiver_params) = self.lambda_receiver_shape();
        let mut sig = CallSig::metadata_function(
            parameters.len(),
            parameters.iter().map(|p| p.name.clone()).collect(),
            parameters.iter().map(|p| p.has_default()).collect(),
            lambda_receivers,
            lambda_receiver_params,
            parameters.iter().map(|p| p.inline_modifier()).collect(),
            self.vararg_index()
                .map(|index| index + self.context_count()),
        );
        for (ordinal, (parameter, kind)) in self
            .context_params()
            .iter()
            .zip(self.context_parameter_kinds())
            .enumerate()
        {
            sig.parameter_identities[ordinal] = match kind {
                ContextParameterKind::Named => ResolvedParameterIdentity::ContextValue {
                    ordinal: ordinal as u32,
                    source_name: parameter.name.as_str().into(),
                },
                ContextParameterKind::Anonymous => {
                    ResolvedParameterIdentity::AnonymousContextParameter {
                        ordinal: ordinal as u32,
                    }
                }
                ContextParameterKind::LegacyReceiver => {
                    ResolvedParameterIdentity::LegacyContextReceiver {
                        ordinal: ordinal as u32,
                    }
                }
                ContextParameterKind::None => {
                    panic!("a metadata context prefix must carry a context role")
                }
            };
        }
        sig.platform_nullable_params = parameters.iter().map(|p| p.nullable()).collect();
        sig.only_input_type_formals = self.only_input_type_formals().to_vec();
        sig.reified_type_parameter_ordinals = self.reified_type_parameter_ordinals().to_vec();
        sig.no_infer_params = parameters
            .iter()
            .map(|parameter| parameter.no_infer())
            .collect();
        sig.composable_params = parameters
            .iter()
            .map(|parameter| parameter.composable_fun())
            .collect();
        sig
    }

    /// Decode the semantic receiver-function shape once for every metadata function consumer.
    /// A concrete `Recv.() -> R` carries both the receiver type and the mark; a generic
    /// `T.() -> R` carries only the mark and recovers `T` after call-site substitution.
    pub(super) fn lambda_receiver_shape(&self) -> (Vec<Option<Ty>>, Vec<bool>) {
        (
            self.parameters()
                .map(|p| p.recv_fun_receiver.map(Ty::obj_name))
                .collect(),
            self.parameters().map(|p| p.recv_fun()).collect(),
        )
    }

    pub fn vararg_index(&self) -> Option<usize> {
        self.value_params
            .iter()
            .position(|parameter| parameter.vararg())
    }

    pub fn extension_call_sig(&self) -> CallSig {
        self.member_call_sig()
    }
}

impl ParsedFunction {
    /// A written `companion fun C.name` records `C` as its receiver and sets the static flag, but
    /// it is realized as a facade static with no receiver parameter and named through `C`. Take it
    /// out of the signature shape; `C` stays available as the classifier it is named through.
    /// Returns whether this function is one.
    pub(super) fn take_companion_extension(&mut self) -> bool {
        let companion_extension = self.is_companion && self.has_receiver;
        self.has_receiver &= !companion_extension;
        companion_extension
    }
}

impl MfnFlags {
    /// The receiver shape and source markers `function` declares. `companion_extension` is
    /// what [`ParsedFunction::take_companion_extension`] returned for it.
    pub(super) fn with_declaration_markers(
        self,
        function: &ParsedFunction,
        companion_extension: bool,
    ) -> Self {
        self.with_is_extension(function.has_receiver)
            .with_is_operator(function.is_operator)
            .with_is_infix(function.is_infix)
            .with_is_companion_block_member(
                function.is_companion && !function.has_receiver && !companion_extension,
            )
            .with_is_companion_extension(companion_extension)
            .with_is_synthesized(function.is_synthesized)
            .with_annotations_on_realization(function.annotations_on_realization)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in crate::jvm::metadata) fn blank() -> DecodedFunction {
        DecodedFunction {
            kotlin_name: String::new(),
            jvm_name: String::new(),
            jvm_desc: None,
            visibility: Visibility::Public,
            flags: MfnFlags::default(),
            receiver_class: None,
            ret_class: None,
            ret_alias: None,
            value_params: Vec::new(),
            generic_sig: None,
            contract: None,
            equality_bound: None,
            return_value_status: ReturnValueStatus::Unspecified,
            only_input_type_formals: Vec::new(),
            reified_type_parameter_ordinals: Vec::new(),
            context_params: Vec::new(),
            context_parameter_kinds: Vec::new(),
            annotations: Vec::new(),
            annotation_applications: Vec::new(),
            since_kotlin: None,
            hidden_since: None,
        }
    }

    #[test]
    fn common_function_omits_the_side_record() {
        let function = MetaFn::from_decoded(blank());
        assert!(function.context_params().is_empty());
        assert!(function.context_parameter_kinds().is_empty());
        assert!(function.only_input_type_formals().is_empty());
        assert_eq!(function.equality_bound(), None);
        assert_eq!(function.deprecation(), None);
        // Four empty vectors and an `Option<Ty>` used to sit on every function. The side
        // record is one pointer. Pin the size so those fields cannot move back onto `MetaFn`.
        assert_eq!(size_of::<MetaFn>(), 240);
    }

    #[test]
    fn rare_function_facts_share_one_side_record() {
        let context_type = Ty::obj("sample/metadata6044/Context");
        let equality_bound = Ty::obj("sample/metadata6044/Bound");
        let mut decoded = blank();
        decoded.context_params = vec![MetaValueParam {
            ty: context_type.obj_internal(),
            name: "ctx".to_string(),
            flags: super::super::MvpFlags::default(),
            recv_fun_receiver: None,
        }];
        decoded.context_parameter_kinds = vec![ContextParameterKind::Named];
        decoded.only_input_type_formals = vec!["T".to_string()];
        decoded.reified_type_parameter_ordinals = vec![1];
        decoded.equality_bound = Some(equality_bound);
        let mut function = MetaFn::from_decoded(decoded);
        function.set_deprecation(Some(Box::new(crate::types::DeclaredDeprecation::Java)));
        assert_eq!(function.context_params().len(), 1);
        assert_eq!(function.context_params()[0].name, "ctx");
        assert_eq!(
            function.context_parameter_kinds(),
            &[ContextParameterKind::Named]
        );
        assert_eq!(function.only_input_type_formals(), &["T".to_string()]);
        assert_eq!(function.reified_type_parameter_ordinals(), &[1]);
        assert_eq!(function.equality_bound(), Some(equality_bound));
        assert_eq!(
            function.deprecation(),
            Some(&crate::types::DeclaredDeprecation::Java)
        );
        assert_eq!(function.context_count(), 1);
    }
}
