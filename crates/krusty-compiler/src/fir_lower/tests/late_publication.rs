//! Where members a plugin publishes after lowering land in the class record's member order.

use crate::ir::{
    IrGeneratedDeclarationDebug, IrGeneratedFunctionMetadata, IrGeneratedFunctionMetadataScope,
    IrGeneratedFunctionPublication, IrGeneratedMemberPublication,
};
use crate::metadata::class_builder::ClassMemberOrder;
use crate::metadata::class_declarations::fixtures::generated_function;
use crate::metadata::class_declarations::{add_target_generated_functions, record_all};
use crate::types::{type_name, Ty, Visibility};

fn late_publication_member_order(data: bool) -> Vec<String> {
    let source = format!(
        "interface Greeter {{ fun answer(): Int; val size: Int }}\n\
         {}class Owner(val greeter: Greeter) : Greeter by greeter {{ fun own(): Int = 1 }}\n",
        if data { "data " } else { "" }
    );
    let mut ir = crate::fir_lower::tests::lower_single_source(&source, "LatePublication");
    let owner = type_name("Owner");
    record_all(&mut ir);
    let function = generated_function(&mut ir, true);
    ir.functions[function as usize].name = "late".to_string();
    ir.functions[function as usize].params[0] = Ty::obj_name(owner);
    let class = ir.class_id_by_name(owner).unwrap();
    ir.classes[class as usize].methods.push(function);
    ir.publish_generated_members(
        owner,
        IrGeneratedMemberPublication {
            metadata_scope: IrGeneratedFunctionMetadataScope::Additive,
            functions: vec![IrGeneratedFunctionPublication {
                function,
                parameter_identities: ["self", "output", "serialDesc"]
                    .map(crate::ir::IrParameterIdentity::producer_value)
                    .to_vec(),
                metadata: Some(IrGeneratedFunctionMetadata {
                    source_name: "late".to_string(),
                    visibility: Visibility::Internal,
                }),
                debug: IrGeneratedDeclarationDebug::declaration_line(2),
            }],
        },
    );
    add_target_generated_functions(&mut ir);
    // Refreshing an already published function must not insert it twice or shift indices again.
    add_target_generated_functions(&mut ir);
    let record = ir.class_declarations[&owner].as_ref().unwrap();
    record
        .member_order()
        .iter()
        .map(|member| match member {
            ClassMemberOrder::Function(index) => {
                format!("function:{}", record.methods[*index].name)
            }
            ClassMemberOrder::Property(index) => {
                format!("property:{}", record.props[*index].name)
            }
            _ => panic!("unexpected non-function/property member in the complete record"),
        })
        .collect()
}

#[test]
fn late_publication_follows_the_complete_mixed_structural_run() {
    assert_eq!(
        late_publication_member_order(true),
        [
            "property:greeter",
            "function:own",
            "function:component1",
            "function:copy",
            "function:answer",
            "function:equals",
            "function:hashCode",
            "function:toString",
            "function:late",
            "property:size",
        ]
    );
}

#[test]
fn late_publication_precedes_the_remaining_ordinary_delegation_tail() {
    assert_eq!(
        late_publication_member_order(false),
        [
            "property:greeter",
            "function:own",
            "function:late",
            "function:answer",
            "property:size"
        ]
    );
}
