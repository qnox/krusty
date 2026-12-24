//! The checked member order and value rules of an instantiated Kotlin annotation.

use crate::ir::IrClass;
use crate::types::Ty;

pub const ANNOTATION_MEMBER_HASH_MULTIPLIER: i32 = 127;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AnnotationValueComparison {
    Value,
    ArrayContents,
    FloatBits,
}

#[derive(Clone, Copy)]
pub struct AnnotationMember<'a> {
    pub name: &'a str,
    pub ty: Ty,
    pub comparison: AnnotationValueComparison,
}

impl AnnotationMember<'_> {
    pub fn name_hash_weight(self) -> i32 {
        let hash = self.name.encode_utf16().fold(0i32, |hash, unit| {
            hash.wrapping_mul(31).wrapping_add(i32::from(unit))
        });
        hash.wrapping_mul(ANNOTATION_MEMBER_HASH_MULTIPLIER)
    }
}

/// The annotation members a backend must realize using its target's object and array representation.
pub struct AnnotationInstancePlan<'a> {
    pub prefix: String,
    pub members: Vec<AnnotationMember<'a>>,
}

impl<'a> AnnotationInstancePlan<'a> {
    /// Derive the contract from the annotation interface identity and ordered checked fields.
    pub fn of(class: &'a IrClass) -> Self {
        let name = class
            .annotation_impl_of
            .unwrap_or_else(|| class.fq_name_id())
            .kotlin_qualified_name();
        let members = class
            .fields
            .iter()
            .map(|field| {
                let non_null = field.ty.non_null_keeping_mutability();
                let comparison = if non_null.is_array() {
                    AnnotationValueComparison::ArrayContents
                } else if matches!(non_null, Ty::Float | Ty::Double) {
                    AnnotationValueComparison::FloatBits
                } else {
                    AnnotationValueComparison::Value
                };
                AnnotationMember {
                    name: &field.name,
                    ty: field.ty,
                    comparison,
                }
            })
            .collect();
        Self {
            prefix: format!("@{name}("),
            members,
        }
    }

    /// The literal that immediately precedes a member's rendered value.
    pub fn label(&self, index: usize) -> String {
        let separator = if index == 0 { "" } else { ", " };
        format!("{separator}{}=", self.members[index].name)
    }
}
