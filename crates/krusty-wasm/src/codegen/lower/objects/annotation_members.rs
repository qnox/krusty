//! The `equals`, `hashCode` and `toString` an annotation instance has over its members.
//!
//! Kotlin defines the three by the members rather than by identity, and the language gives no way
//! to write them, so an annotation class's table holds bodies synthesized from its declared
//! members (see `FileClasses::annotation_members`):
//!
//! * `equals` is a type test of the operand followed by each member's comparison, an array member
//!   by its contents;
//! * `hashCode` sums, over the members, `127 * name.hashCode() xor value.hashCode()`, an array
//!   member by its contents;
//! * `toString` prints `@Name(first=…, second=…)`, `Name` being the Kotlin qualified name and an
//!   array member printed by its contents.

use krusty::backend::annotation_members::{AnnotationInstancePlan, AnnotationValueComparison};
use krusty::backend::class_tables::AnyMember;
use krusty::ir::ClassId;
use krusty::types::Ty;

use super::super::super::super::encode::{BlockType, Function, HeapType, Module};
use super::super::super::super::runtime::{Runtime, ADD32, EQZ32, XOR32};
use super::super::super::classes::FileClasses;
use super::super::generated_members::Operand;
use super::super::{carrier, Body, FileContext, Unsupported};
use super::any;

pub(super) fn define_annotation_members(
    context: &FileContext<'_>,
    classes: &FileClasses,
    module: &mut Module,
    runtime: &mut Runtime,
) -> Result<(), Unsupported> {
    for &(class, member, function, ty) in &classes.annotation_members {
        let declaration = &context.ir.classes[class as usize];
        let plan = AnnotationInstancePlan::of(declaration);
        let mut parameters = vec![Ty::obj_name(declaration.fq_name)];
        let result = match member {
            AnyMember::Equals => {
                parameters.push(any());
                Ty::Boolean
            }
            AnyMember::HashCode => Ty::Int,
            AnyMember::ToString => Ty::String,
        };
        let mut body = Body::new(
            context,
            module,
            runtime,
            &parameters,
            krusty::fx_hash::HashMap::default(),
            result,
        );
        match member {
            AnyMember::Equals => body.annotation_equals(classes, class, &plan)?,
            AnyMember::HashCode => body.annotation_hash_code(classes, class, &plan)?,
            AnyMember::ToString => body.annotation_to_string(classes, class, &plan)?,
        }
        let (code, locals) = body.finish();
        module.define(function, Function { ty, locals, code });
    }
    Ok(())
}

impl Body<'_> {
    /// Read the planned members into locals from an instance of the class's struct type.
    fn read_annotation_members(
        &mut self,
        classes: &FileClasses,
        class: ClassId,
        instance: u32,
        plan: &AnnotationInstancePlan<'_>,
    ) -> Result<Vec<u32>, Unsupported> {
        let ir = self.ir;
        let structure = classes.structure(class);
        let mut members = Vec::new();
        for (index, member) in plan.members.iter().enumerate() {
            let value = carrier(member.ty)?.ok_or_else(|| {
                format!(
                    "an annotation member of `{}` (`{}`)",
                    super::super::describe(member.ty),
                    ir.classes[class as usize].fq_name()
                )
            })?;
            let local = self.local(value);
            self.code
                .local_get(instance)
                .ref_cast(false, HeapType::Concrete(structure))
                .struct_get(structure, classes.field(class, index as u32))
                .local_set(local);
            members.push(local);
        }
        Ok(members)
    }

    fn annotation_equals(
        &mut self,
        classes: &FileClasses,
        class: ClassId,
        plan: &AnnotationInstancePlan<'_>,
    ) -> Result<(), Unsupported> {
        let structure = classes.structure(class);
        let ours = self.read_annotation_members(classes, class, 0, plan)?;
        self.code
            .block(BlockType::Value(crate::encode::ValType::I32));
        self.code
            .local_get(1)
            .ref_test(false, HeapType::Concrete(structure))
            .op(EQZ32)
            .if_(BlockType::Empty)
            .i32_const(0)
            .br(1)
            .end();
        let theirs = self.read_annotation_members(classes, class, 1, plan)?;
        for (member, (ours, theirs)) in plan.members.iter().zip(ours.into_iter().zip(theirs)) {
            if member.comparison == AnnotationValueComparison::ArrayContents {
                self.generated_array_content_equals(
                    Operand::Local(ours),
                    Operand::Local(theirs),
                    member.ty,
                )?;
            } else {
                self.generated_property_equals(
                    Operand::Local(ours),
                    Operand::Local(theirs),
                    member.ty,
                )?;
            }
            self.code
                .op(EQZ32)
                .if_(BlockType::Empty)
                .i32_const(0)
                .br(1)
                .end();
        }
        self.code.i32_const(1).end();
        Ok(())
    }

    fn annotation_hash_code(
        &mut self,
        classes: &FileClasses,
        class: ClassId,
        plan: &AnnotationInstancePlan<'_>,
    ) -> Result<(), Unsupported> {
        let locals = self.read_annotation_members(classes, class, 0, plan)?;
        self.code.i32_const(0);
        for (member, local) in plan.members.iter().zip(locals) {
            self.code.i32_const(member.name_hash_weight());
            self.generated_property_hash(Operand::Local(local), member.ty)?;
            self.code.op(XOR32).op(ADD32);
        }
        Ok(())
    }

    fn annotation_to_string(
        &mut self,
        classes: &FileClasses,
        class: ClassId,
        plan: &AnnotationInstancePlan<'_>,
    ) -> Result<(), Unsupported> {
        let locals = self.read_annotation_members(classes, class, 0, plan)?;
        let concat = self.runtime.string_concat;
        self.string_constant(&plan.prefix);
        for (index, (member, local)) in plan.members.iter().zip(locals).enumerate() {
            self.string_constant(&plan.label(index));
            self.code.call(concat);
            if member.comparison == AnnotationValueComparison::ArrayContents {
                self.generated_array_to_string(Operand::Local(local), member.ty)?;
            } else {
                self.code.local_get(local);
                self.stacked_string_of(member.ty)?;
            }
            self.code.call(concat);
        }
        self.string_constant(")");
        self.code.call(concat);
        Ok(())
    }
}
