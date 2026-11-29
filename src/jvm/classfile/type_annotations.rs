//! A member's `RuntimeInvisibleTypeAnnotations`: annotations written on a type used inside the
//! member's own type, such as the `@Nullable` of `Holder<@Nullable String>`.

use super::ClassWriter;

/// The member type a type annotation sits on (JVMS 4.7.20.1, `target_type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeAnnotationTarget {
    /// The type of a field.
    Field,
    /// The return type of a method.
    Return,
    /// The type of the formal parameter with this index.
    Parameter(u8),
}

/// One `type_path` entry (JVMS 4.7.20.2): a step into a wildcard bound or a type argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeAnnotationStep {
    WildcardBound,
    Argument(u8),
}

/// An annotation, without element values, applied to the type `path` leads to below a member's
/// type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeAnnotation {
    pub target: TypeAnnotationTarget,
    pub path: Vec<TypeAnnotationStep>,
    /// The annotation's class as a field descriptor (`Lorg/jetbrains/annotations/Nullable;`).
    pub annotation: String,
}

impl ClassWriter {
    /// Attach `annotations` to a previously-added method or field, matched by name and descriptor.
    /// A member the class does not carry takes none.
    pub fn set_member_type_annotations(
        &mut self,
        name: &str,
        desc: &str,
        annotations: &[TypeAnnotation],
    ) {
        if annotations.is_empty() {
            return;
        }
        let key = (self.cp.utf8(name), self.cp.utf8(desc));
        let encoded = annotations
            .iter()
            .map(|annotation| {
                let mut out = Vec::new();
                match annotation.target {
                    TypeAnnotationTarget::Field => out.push(0x13),
                    TypeAnnotationTarget::Return => out.push(0x14),
                    TypeAnnotationTarget::Parameter(index) => out.extend([0x16, index]),
                }
                out.push(annotation.path.len() as u8);
                for step in &annotation.path {
                    out.extend(match step {
                        TypeAnnotationStep::WildcardBound => [2, 0],
                        TypeAnnotationStep::Argument(index) => [3, *index],
                    });
                }
                let annotation_type = self.cp.utf8(&annotation.annotation);
                out.extend(annotation_type.to_be_bytes());
                out.extend(0u16.to_be_bytes());
                out
            })
            .collect::<Vec<_>>();
        self.type_annotations
            .entry(key)
            .or_default()
            .extend(encoded);
    }
}
