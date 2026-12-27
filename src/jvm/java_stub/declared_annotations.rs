//! The annotations a stub publishes for its declarations: the nullability each states, and the
//! uses a provider reads by their own declaration, such as JSR-305 nicknames and defaults.

use super::*;
use crate::ir::{AnnoValue, AppliedAnnotation, DeclarationAnnotations, RetainedAnnotation};
use crate::java_source::SrcAnnotation;
use crate::jvm::classfile::ACC_SYNTHETIC;
use crate::types::AnnotationRetention;

impl Resolver<'_> {
    /// The nullability annotation qualifying the outermost `ty`, as the field descriptor of the
    /// annotation type its spelling resolves to. Stub classfiles publish this normalized provider
    /// fact as a declaration annotation; annotations on array components and nested arguments stay
    /// on their own source type-use paths and therefore cannot qualify the enclosing type.
    pub(super) fn nullability_annotation(&self, ty: &SrcType) -> Option<String> {
        for annotation in ty.modifier_annotations() {
            let Some((qualifier, descriptor)) = self.resolved_nullability_annotation(annotation)
            else {
                continue;
            };
            // A type-use-only qualifier written in the modifier prefix applies to the component
            // type of an array. Declaration-site qualifiers instead apply to the member itself.
            if qualifier.permits_declaration_site || ty.array == 0 {
                return Some(descriptor);
            }
        }
        let nested_depth = self
            .internal_of_with_depth(&ty.name)
            .map_or(0, |resolved| resolved.nested_depth);
        ty.outer_type_annotations(nested_depth)
            .find_map(|annotation| {
                self.resolved_nullability_annotation(annotation)
                    .map(|(_, descriptor)| descriptor)
            })
    }

    /// The nullability qualifiers on the types written inside `ty`'s type arguments, as the type
    /// annotations a classfile states them with: `Holder<@Nullable String, ? extends @NonNull T>`
    /// qualifies `[Argument(0)]` and `[Argument(1), WildcardBound]`. A classifier a qualifying type
    /// encloses (`Outer<A>.Inner<B>`) and an array element are addressed by path steps the stub does
    /// not write, so their arguments stay unqualified.
    pub(super) fn argument_type_annotations(
        &self,
        ty: &SrcType,
        target: TypeAnnotationTarget,
    ) -> Vec<TypeAnnotation> {
        let mut annotations = Vec::new();
        self.collect_argument_type_annotations(ty, target, &mut Vec::new(), &mut annotations);
        annotations
    }

    pub(super) fn collect_argument_type_annotations(
        &self,
        ty: &SrcType,
        target: TypeAnnotationTarget,
        path: &mut Vec<TypeAnnotationStep>,
        out: &mut Vec<TypeAnnotation>,
    ) {
        // The arguments belong to the last written segment; a package-qualified spelling
        // (`java.util.List<...>`) has segments before it. A nested classifier or an enclosing
        // type with arguments of its own is addressed by path steps the stub does not write.
        let (Some((segment, enclosing)), 0, true) = (
            ty.segments.split_last(),
            ty.array,
            self.written_through_static_members(&ty.name),
        ) else {
            return;
        };
        if enclosing.iter().any(|segment| !segment.args.is_empty()) {
            return;
        }
        for (index, argument) in segment.args.iter().enumerate() {
            let Ok(index) = u8::try_from(index) else {
                return;
            };
            let depth = path.len();
            path.push(TypeAnnotationStep::Argument(index));
            if argument.wildcard.is_some() {
                path.push(TypeAnnotationStep::WildcardBound);
            }
            let nested_depth = self
                .internal_of_with_depth(&argument.name)
                .map_or(0, |resolved| resolved.nested_depth);
            if let Some((_, descriptor)) = argument
                .outer_type_annotations(nested_depth)
                .find_map(|annotation| self.resolved_nullability_annotation(annotation))
            {
                out.push(TypeAnnotation {
                    target,
                    path: path.clone(),
                    annotation: descriptor,
                });
            }
            self.collect_argument_type_annotations(argument, target, path, out);
            path.truncate(depth);
        }
    }

    /// The qualifier `annotation` states, with the descriptor a stub publishes it under.
    pub(super) fn resolved_nullability_annotation(
        &self,
        annotation: &SrcAnnotation,
    ) -> Option<(
        crate::jvm::java_nullability_qualifiers::NullabilityQualifier,
        String,
    )> {
        let internal = self.internal_of(&annotation.spelling)?;
        let identity = crate::types::type_name(&internal);
        let qualifier = crate::jvm::java_nullability_qualifiers::nullability_qualifier(
            identity,
            annotation.when(),
        )?;
        // The stub writes the annotation without its elements, so a `when` that states something
        // else than the bare annotation is published as the annotation that states it.
        let bare = crate::jvm::java_nullability_qualifiers::nullability_qualifier(identity, None);
        let descriptor = match bare {
            Some(bare) if bare.nullability == qualifier.nullability => format!("L{internal};"),
            _ => crate::jvm::java_nullability_qualifiers::JSR305_NULLABLE_DESCRIPTOR.to_owned(),
        };
        Some((qualifier, descriptor))
    }

    /// The uses among `written` as the classfile states them, with the element values that name
    /// enum constants. `java.lang`'s annotations are the language's own and are not published.
    pub(super) fn declared_annotations<'u>(
        &self,
        written: impl IntoIterator<Item = &'u SrcAnnotation>,
    ) -> Vec<AppliedAnnotation> {
        written
            .into_iter()
            .filter_map(|annotation| self.declared_annotation(annotation))
            .collect()
    }

    /// [`Self::declared_annotations`] of a member's type position, without the nullability
    /// qualifiers [`Self::nullability_annotation`] already publishes.
    pub(super) fn member_annotations(&self, ty: &SrcType) -> DeclarationAnnotations {
        retained(
            self.declared_annotations(
                ty.modifier_annotations()
                    .filter(|written| self.resolved_nullability_annotation(written).is_none()),
            ),
        )
    }

    fn declared_annotation(&self, written: &SrcAnnotation) -> Option<AppliedAnnotation> {
        let internal = self.internal_of(&written.spelling)?;
        if internal.starts_with("java/lang/") {
            return None;
        }
        let values = written
            .names
            .iter()
            .filter_map(|names| {
                let mut constants = names
                    .values
                    .iter()
                    .map(|value| self.enum_constant(value))
                    .collect::<Option<Vec<_>>>()?;
                let value = if names.array {
                    AnnoValue::Array(constants)
                } else {
                    constants.pop()?
                };
                Some((names.element.clone(), value))
            })
            .collect();
        Some(AppliedAnnotation {
            source_line: 0,
            internal: crate::types::type_name(&internal),
            values,
            written_order: None,
        })
    }

    /// The enum constant `written` names: `When.MAYBE`, or a statically imported `FIELD`.
    fn enum_constant(&self, written: &str) -> Option<AnnoValue> {
        let (owner, constant) = match written.rsplit_once('.') {
            Some((owner, constant)) => (self.internal_of(owner)?, constant),
            None => (self.statically_imported_owner(written)?, written),
        };
        Some(AnnoValue::enum_entry(
            crate::types::type_name(&owner),
            constant.to_string(),
        ))
    }

    /// The class a static import brings the member `name` from.
    fn statically_imported_owner(&self, name: &str) -> Option<String> {
        let imports = || self.ctx.imports.iter().filter(|import| import.is_static);
        if let Some(owner) = imports()
            .filter(|import| !import.wildcard)
            .filter_map(|import| import.path.rsplit_once('.'))
            .find_map(|(owner, member)| (member == name).then_some(owner))
        {
            return self.internal_of(owner);
        }
        imports()
            .filter(|import| import.wildcard)
            .find_map(|import| self.internal_of(&import.path))
    }

    /// The `package-info` classfile of a file whose `package` declaration is annotated.
    pub(super) fn package_info(&self) -> Option<(String, Vec<u8>)> {
        let annotations = self.declared_annotations(&self.ctx.package_annotations);
        if annotations.is_empty() || self.ctx.package.is_empty() {
            return None;
        }
        let internal = format!("{}/package-info", self.ctx.package);
        let mut writer = ClassWriter::new(&internal, "java/lang/Object");
        writer.set_access(ACC_INTERFACE | ACC_ABSTRACT | ACC_SYNTHETIC);
        writer.set_runtime_annotations(&annotations);
        Some((internal, writer.finish()))
    }
}

/// `annotations` for a member, all runtime-visible so a classfile reader meets them.
pub(super) fn retained(annotations: Vec<AppliedAnnotation>) -> DeclarationAnnotations {
    DeclarationAnnotations::new(
        annotations
            .into_iter()
            .map(|annotation| RetainedAnnotation {
                retention: AnnotationRetention::Runtime,
                annotation,
                facts: Default::default(),
            })
            .collect(),
    )
}
