//! A member's `RuntimeInvisibleTypeAnnotations`: annotations written on a type used inside the
//! member's own type, such as the `@Nullable` of `Holder<@Nullable String>`.

use super::{u2, u4, ClassWriter};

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

    pub(super) fn type_annotations_attr_name(&mut self) -> Option<u16> {
        (!self.type_annotations.is_empty()).then(|| self.cp.utf8("RuntimeInvisibleTypeAnnotations"))
    }

    pub(super) fn has_type_annotations(&self, name: u16, desc: u16) -> bool {
        self.type_annotations.contains_key(&(name, desc))
    }

    pub(super) fn write_type_annotations(
        &self,
        out: &mut Vec<u8>,
        attr_name: Option<u16>,
        name: u16,
        desc: u16,
    ) {
        if let Some(annotations) = self.type_annotations.get(&(name, desc)) {
            write_annotation_attr(out, attr_name, annotations);
        }
    }
}

/// Write a `Runtime[In]VisibleAnnotations` attribute: `name_index`, `length`, `num_annotations`, then
/// the pre-encoded `annotation` structures. No-op when there are no annotations.
pub(super) fn write_annotation_attr(out: &mut Vec<u8>, name_index: Option<u16>, anns: &[Vec<u8>]) {
    if anns.is_empty() {
        return;
    }
    u2(
        out,
        name_index.expect("annotation attr name interned when a field carries annotations"),
    );
    let body_len = 2 + anns.iter().map(|a| a.len()).sum::<usize>();
    u4(out, body_len as u32);
    u2(out, anns.len() as u16);
    for a in anns {
        out.extend_from_slice(a);
    }
}
