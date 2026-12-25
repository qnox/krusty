use super::*;
use krusty::backend::Backend;
use krusty::libraries::CompilerIntrinsic;

#[test]
fn the_exact_provider_operation_is_the_shared_string_read_capability() {
    assert_eq!(
        member_operation(CompilerIntrinsic::StringGet),
        Some(IrIntrinsic::StringGet)
    );
    assert_eq!(
        member_operation(CompilerIntrinsic::StringLength),
        Some(IrIntrinsic::StringLength)
    );
    for operation in [
        CompilerIntrinsic::StringPlus,
        CompilerIntrinsic::ArrayGet,
    ] {
        assert_eq!(member_operation(operation), None);
    }
    for target in crate::WasmTarget::ALL {
        assert!(crate::WasmBackend::new(target)
            .realizes_dependency_intrinsic(CompilerIntrinsic::StringGet));
    }
}

#[test]
fn a_string_read_rejects_changed_parameter_result_default_or_extension_roles() {
    assert_eq!(string_get_frame(&[Ty::Int], Ty::Char, &[], None), Ok(()));
    for (params, ret, defaults, extension) in [
        (Vec::new(), Ty::Char, Vec::new(), None),
        (vec![Ty::Long], Ty::Char, Vec::new(), None),
        (vec![Ty::Int, Ty::Int], Ty::Char, Vec::new(), None),
        (vec![Ty::Int], Ty::Int, Vec::new(), None),
        (vec![Ty::Int], Ty::Char, vec![0], None),
        (vec![Ty::Int], Ty::Char, Vec::new(), Some(0)),
    ] {
        assert_eq!(
            string_get_frame(&params, ret, &defaults, extension),
            Err("an authenticated string read with a mismatched call frame".into())
        );
    }
}

#[test]
fn string_plus_is_a_wasm_dependency_capability() {
    for target in crate::WasmTarget::ALL {
        assert!(crate::WasmBackend::new(target)
            .realizes_dependency_intrinsic(CompilerIntrinsic::StringPlus));
    }
}

#[test]
fn a_provider_to_string_is_the_template_conversion_and_checks_its_call_frame() {
    assert_eq!(
        member_operation(CompilerIntrinsic::NullableAnyToString),
        Some(IrIntrinsic::NullableAnyToString {
            inline_dependency: None
        })
    );
    let operation = IrIntrinsic::NullableAnyToString {
        inline_dependency: None,
    };
    assert_eq!(call_frame(operation, &[], Ty::String, &[], None), Ok(()));
    assert_eq!(
        call_frame(operation, &[Ty::Char], Ty::String, &[], Some(0)),
        Ok(())
    );
    for (params, ret, defaults, extension) in [
        (vec![Ty::Int], Ty::String, Vec::new(), None),
        (Vec::new(), Ty::Int, Vec::new(), None),
        (Vec::new(), Ty::String, vec![0], None),
        (Vec::new(), Ty::String, Vec::new(), Some(0)),
    ] {
        assert_eq!(
            call_frame(operation, &params, ret, &defaults, extension),
            Err("an authenticated `toString` with a mismatched call frame".into())
        );
    }
}
