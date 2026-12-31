use super::*;
use cranelift_codegen::ir::ArgumentExtension;
use cranelift_codegen::settings::OptLevel;

#[test]
fn a_nullable_primitive_is_carried_as_a_reference() {
    assert_eq!(machine_carrier(Ty::Int), Carrier::Scalar(types::I32, true));
    assert_eq!(
        machine_carrier(Ty::nullable(Ty::Int)),
        Carrier::Ref,
        "`Int?` must represent `null`, so it boxes exactly as it does on the JVM"
    );
    assert_eq!(machine_carrier(Ty::Unit), Carrier::Void);
    assert_eq!(machine_carrier(Ty::String), Carrier::Ref);
}

#[test]
fn narrow_scalars_extend_to_the_c_abi_by_their_kotlin_signedness() {
    // `Byte` is signed and `Char` is not; passing either to the runtime in a 32-bit register
    // must extend it the way the C prototype's type does, or `kt_println_char('é')` prints a
    // negative code point.
    assert!(machine_carrier(Ty::Byte).abi_param().unwrap().extension == ArgumentExtension::Sext);
    assert!(machine_carrier(Ty::Char).abi_param().unwrap().extension == ArgumentExtension::Uext);
    assert!(machine_carrier(Ty::Boolean).abi_param().unwrap().extension == ArgumentExtension::Uext);
    assert!(machine_carrier(Ty::Int).abi_param().unwrap().extension == ArgumentExtension::None);
}

#[test]
fn only_a_verified_build_runs_the_cranelift_verifier() {
    for &target in NativeTarget::ALL {
        assert!(
            !isa_for(target, false).unwrap().flags().enable_verifier(),
            "{target}"
        );
        assert!(
            isa_for(target, true).unwrap().flags().enable_verifier(),
            "{target}"
        );
    }
}

#[test]
fn every_target_compiles_with_the_optimizer() {
    for &target in NativeTarget::ALL {
        let isa = isa_for(target, false).unwrap();
        assert!(isa.flags().opt_level() == OptLevel::Speed, "{target}");
    }
}
