//! The Kotlin type a Java field declares.
//!
//! Java's type-use flexibility applies while a field still names its boxed references and
//! collection interfaces, exactly as it does for a method signature.

use super::generic_signatures::{parse_declared_field_gsig, parse_field_gsig};
use super::java_nullability::java_field_type;
use super::java_nullness_scope::JavaNullnessScope;
use super::return_types::java_collection_return_lower_bound;
use super::JvmLibraries;
use crate::jvm::classreader::{ClassInfo, FieldSig};
use crate::libraries::LibraryCallable;
use crate::types::Ty;

impl JvmLibraries {
    /// The Kotlin type of a Java field. `Map<String, Integer>` is `(Mutable)Map<String!, Int!>!`;
    /// semanticizing first would unbox the arguments and publish a rigid read-only face, exactly as
    /// it would for a method's result.
    pub(super) fn java_field_declared_type(
        &self,
        parsed: Option<Ty>,
        erased: Ty,
        field: &super::super::classreader::FieldSig,
        scope: JavaNullnessScope,
    ) -> Ty {
        let qualified = |ty: Ty| {
            java_field_type(
                java_collection_return_lower_bound(ty),
                field.access,
                field.nullability,
                &field.type_argument_nullability,
                scope,
            )
        };
        let ty = match parsed {
            Some(parsed) => self.semanticize_jvm_type(qualified(parsed)),
            None => qualified(erased),
        };
        self.java_raw_occurrences(ty)
    }

    /// `field` of `class` with the qualifiers its containers state on it. The caller's class is
    /// as it was read.
    pub(super) fn qualified_field(&self, field: &FieldSig, class: &ClassInfo) -> Option<FieldSig> {
        let declaring = self.cp.find_name(class.this_class)?;
        self.java_qualified_class(declaring)
            .fields
            .iter()
            .find(|candidate| {
                candidate.name == field.name && candidate.descriptor == field.descriptor
            })
            .cloned()
    }

    /// Mark the read `getter` of an instance `field` of `class` with the warning its qualifiers
    /// state, as a static field's read is.
    pub(super) fn mark_instance_field_read(
        &self,
        getter: &mut LibraryCallable,
        field: &FieldSig,
        field_ty: Ty,
        class: &ClassInfo,
    ) {
        let warns = self
            .qualified_field(field, class)
            .is_some_and(|field| field.warns_nullable);
        let guarded = !class.meta.is_present()
            && java_field_read_is_guarded(field_ty, &field.descriptor, field.access, false);
        mark_field_read(getter, warns, guarded);
    }

    /// The type an instance field of a Java class declares, from its `Signature`.
    pub(super) fn java_instance_field_type(
        &self,
        field: &super::super::classreader::FieldSig,
        erased: Ty,
        class: &ClassInfo,
    ) -> Ty {
        let qualified = self.qualified_field(field, class);
        let field = qualified.as_ref().unwrap_or(field);
        let parsed = field.signature.as_deref().and_then(|signature| {
            parse_declared_field_gsig(
                signature,
                &field.descriptor,
                &self.member_class_formal_bounds(class),
            )
            .map(|(ty, _)| ty)
        });
        self.java_field_declared_type(parsed, erased, field, self.java_nullness_scope(class))
    }

    /// The type an instance field of a Kotlin class has when its metadata declares none.
    pub(super) fn kotlin_field_signature_type(
        &self,
        field: &super::super::classreader::FieldSig,
        erased: Ty,
        class: &ClassInfo,
    ) -> Ty {
        field
            .signature
            .as_deref()
            .and_then(|signature| {
                parse_field_gsig(
                    signature,
                    &field.descriptor,
                    &self.member_class_formal_bounds(class),
                )
            })
            .map(|(ty, _)| self.semanticize_jvm_type(ty))
            .unwrap_or(erased)
    }
}

/// A static field's declared `Signature` when it names no type variable.
pub(super) fn parse_declared_concrete_field_gsig(
    signature: &str,
    erased_descriptor: &str,
) -> Option<Ty> {
    let (ty, has_free) =
        parse_declared_field_gsig(signature, erased_descriptor, &Default::default())?;
    (!has_free).then_some(ty)
}

/// A Java field only warns that a read may be `null` where its qualifiers say so.
pub(super) fn mark_field_read(getter: &mut LibraryCallable, warns_nullable: bool, guarded: bool) {
    getter.enhanced_result.marks = crate::libraries::TypeEnhancement::new(guarded, Vec::new())
        .with_use_warning(warns_nullable);
}

/// Whether kotlinc guards a read of a Java field where it is committed to a non-null type.
///
/// A field's qualifiers (`@NotNull`, a `@NullMarked` container) make its type rigid not-null, yet
/// the read keeps the `EnhancedNullability` attribute that nothing has checked, so `fun f(): T =
/// Holder.FIELD` asserts the value, where the same qualifier on a method result asserts nothing.
/// An enum constant and a compile-time constant are never `null`.
pub(super) fn java_field_read_is_guarded(
    ty: Ty,
    descriptor: &str,
    access: u16,
    has_constant: bool,
) -> bool {
    !has_constant
        && access & crate::jvm::classreader::ACC_ENUM == 0
        // The Java declaration, not the Kotlin type: a boxed `Integer` is an `Int` here.
        && descriptor.starts_with(['L', '['])
        && !ty.is_nullable()
        && !ty.is_platform_nullable()
}
