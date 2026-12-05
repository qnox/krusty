//! The `equals`, `hashCode` and `toString` an annotation instance answers with.

use krusty::backend::annotation_members::{AnnotationInstancePlan, AnnotationValueComparison};

use super::*;

impl FileLowering<'_> {
    /// An ANNOTATION instance's `equals`, `hashCode` and `toString`: the same answers Kotlin gives,
    /// which are the MEMBERS' and not the object's identity.
    ///
    /// An array member is compared, hashed and rendered by CONTENT — the one place these differ
    /// from a data class's, where an array member is compared by identity. `hashCode` is the
    /// contract sum of `(127 * name.hashCode()) xor value.hashCode()` over the members, and a
    /// program can read it: the corpus computes that sum in Kotlin and compares.
    pub(super) fn define_annotation_member(
        &mut self,
        class: ClassId,
        member: AnyMember,
        id: FuncId,
    ) -> Result<(), Unsupported> {
        let layout = self.model.layout(class).clone();
        let declaration = self.ir.classes[class as usize].clone();
        let plan = AnnotationInstancePlan::of(&declaration);
        let name = format!("{}.{member:?}", declaration.fq_name());
        let descriptor = self.classes[class as usize].descriptor;
        let members = plan
            .members
            .iter()
            .enumerate()
            .map(|(index, member)| (member, layout.fields[index].offset as i32))
            .collect::<Vec<_>>();
        for (member, _) in &members {
            let ty = member.ty;
            if self.carrier(ty).clif().is_none() {
                return Err(declined!(
                    "an annotation member of `{ty:?}` (`{}`)",
                    declaration.fq_name()
                ));
            }
        }
        match member {
            AnyMember::Equals => {
                let signature = self.signature_of(&[any(), any()], Ty::Boolean)?;
                self.emit_function(id, signature, Ty::Boolean, &name, &mut |body, params| {
                    let (left, right) = (params[0], params[1]);
                    let differs = body.builder.create_block();
                    let type_address = body.data_address(descriptor);
                    let same_type = body
                        .runtime_call(
                            "kt_is_instance",
                            &[any(), any()],
                            Ty::Boolean,
                            &[right, type_address],
                        )?
                        .expect("`kt_is_instance` returns a Boolean");
                    let compare = body.builder.create_block();
                    body.builder
                        .ins()
                        .brif(same_type, compare, &[], differs, &[]);
                    body.continue_in(compare);
                    body.builder.seal_block(compare);
                    for (member, offset) in &members {
                        let clif = body.carrier(member.ty).clif().expect("checked above");
                        let mine = body.builder.ins().load(clif, trusted(), left, *offset);
                        let theirs = body.builder.ins().load(clif, trusted(), right, *offset);
                        let equal = match member.comparison {
                            AnnotationValueComparison::ArrayContents => body
                                .runtime_call(
                                    "kt_array_content_equals",
                                    &[any(), any()],
                                    Ty::Boolean,
                                    &[mine, theirs],
                                )?
                                .expect("`kt_array_content_equals` returns a Boolean"),
                            AnnotationValueComparison::FloatBits => {
                                let bits = if clif == types::F32 {
                                    types::I32
                                } else {
                                    types::I64
                                };
                                let mine = body.canonical_bits_of(mine, bits);
                                let theirs = body.canonical_bits_of(theirs, bits);
                                body.builder.ins().icmp(IntCC::Equal, mine, theirs)
                            }
                            AnnotationValueComparison::Value => {
                                body.values_equal(mine, theirs, member.ty)?
                            }
                        };
                        let next = body.builder.create_block();
                        body.builder.ins().brif(equal, next, &[], differs, &[]);
                        body.continue_in(next);
                        body.builder.seal_block(next);
                    }
                    let yes = body.builder.ins().iconst(types::I8, 1);
                    body.builder.ins().return_(&[yes]);
                    body.terminate();
                    body.continue_in(differs);
                    body.builder.seal_block(differs);
                    let no = body.builder.ins().iconst(types::I8, 0);
                    body.builder.ins().return_(&[no]);
                    body.terminate();
                    Ok(())
                })
            }
            AnyMember::HashCode => {
                let signature = self.signature_of(&[any()], Ty::Int)?;
                self.emit_function(id, signature, Ty::Int, &name, &mut |body, params| {
                    let mut sum = body.builder.ins().iconst(types::I32, 0);
                    for (member, offset) in &members {
                        let clif = body.carrier(member.ty).clif().expect("checked above");
                        let value = body.builder.ins().load(clif, trusted(), params[0], *offset);
                        let hash = if member.comparison == AnnotationValueComparison::ArrayContents
                        {
                            body.runtime_call(
                                "kt_array_content_hash_code",
                                &[any()],
                                Ty::Int,
                                &[value],
                            )?
                            .expect("`kt_array_content_hash_code` returns an Int")
                        } else {
                            body.value_hash(value, member.ty)?
                        };
                        let weight = body
                            .builder
                            .ins()
                            .iconst(types::I32, i64::from(member.name_hash_weight()));
                        let contribution = body.builder.ins().bxor(weight, hash);
                        sum = body.builder.ins().iadd(sum, contribution);
                    }
                    body.builder.ins().return_(&[sum]);
                    body.terminate();
                    Ok(())
                })
            }
            AnyMember::ToString => {
                let signature = self.signature_of(&[any()], any())?;
                self.emit_function(id, signature, any(), &name, &mut |body, params| {
                    let mut text = body.string_literal(plan.prefix.as_bytes())?;
                    for (index, (member, offset)) in members.iter().enumerate() {
                        let head = body.string_literal(plan.label(index).as_bytes())?;
                        text = body.join(text, head)?;
                        let clif = body.carrier(member.ty).clif().expect("checked above");
                        let value = body.builder.ins().load(clif, trusted(), params[0], *offset);
                        let rendered =
                            if member.comparison == AnnotationValueComparison::ArrayContents {
                                body.runtime_call(
                                    "kt_array_content_to_string",
                                    &[any()],
                                    any(),
                                    &[value],
                                )?
                                .expect("`kt_array_content_to_string` returns a string")
                            } else {
                                let boxed = body
                                    .convert(value, Some(member.ty), any())?
                                    .expect("a member is never `Unit`");
                                body.runtime_call("kt_to_string", &[any()], any(), &[boxed])?
                                    .expect("`kt_to_string` returns a string")
                            };
                        text = body.join(text, rendered)?;
                    }
                    let tail = body.string_literal(b")")?;
                    let whole = body.join(text, tail)?;
                    body.builder.ins().return_(&[whole]);
                    body.terminate();
                    Ok(())
                })
            }
        }
    }
}
