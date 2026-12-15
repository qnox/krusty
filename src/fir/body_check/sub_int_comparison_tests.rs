//! The checked operands of a primitive relational operator: Byte and Short widen to Int, Char keeps
//! its operands.

use super::test_support::{
    checked_function_body_with_platform, jvm_stdlib_semantics, root_expression,
};
use super::*;

#[test]
fn sub_int_relational_operators_widen_to_int_while_char_keeps_its_operands() {
    for (source, function, direct_relational) in [
        (
            "fun less(a: Byte, b: Short): Boolean = a < b\n",
            "less",
            true,
        ),
        (
            "fun lessBytes(a: Byte, b: Byte): Boolean = a < b\n",
            "lessBytes",
            true,
        ),
    ] {
        let (body, _) =
            checked_function_body_with_platform(source, function, jvm_stdlib_semantics());
        let FirExprKind::ComparisonCall { call, .. } = &body
            .expr(root_expression(&body))
            .expect("primitive comparison call")
            .kind
        else {
            panic!("primitive comparison must become a checked ComparisonCall: {source}")
        };
        assert!(matches!(
            call.target,
            FirCallTarget::Intrinsic {
                operation: FirIntrinsic::PrimitiveCompare {
                    operand,
                    direct_relational: dr,
                },
                ..
            } if operand.get() == Ty::Int && dr == direct_relational
        ));
        assert!(matches!(
            call.dispatch_receiver,
            Some(FirReceiver {
                conversion: Some(FirConversion {
                    kind: FirConversionKind::NumericWidening { to },
                    ..
                }),
                ..
            }) if to.get() == Ty::Int
        ));
        assert!(matches!(
            call.arguments.as_ref(),
            [FirCallArgument::Expression {
                parameter: 0,
                conversion: Some(FirConversion {
                    kind: FirConversionKind::NumericWidening { to },
                    ..
                }),
                ..
            }] if to.get() == Ty::Int
        ));
    }

    let (body, _) = checked_function_body_with_platform(
        "fun lessChars(a: Char, b: Char): Boolean = a < b\n",
        "lessChars",
        jvm_stdlib_semantics(),
    );
    let FirExprKind::ComparisonCall { call, .. } = &body
        .expr(root_expression(&body))
        .expect("Char comparison call")
        .kind
    else {
        panic!("Char comparison must become a checked ComparisonCall")
    };
    assert!(matches!(
        call.target,
        FirCallTarget::Intrinsic {
            operation: FirIntrinsic::PrimitiveCompare {
                operand,
                direct_relational: true,
            },
            ..
        } if operand.get() == Ty::Int
    ));
    assert!(matches!(
        call.dispatch_receiver,
        Some(FirReceiver {
            conversion: None,
            ..
        })
    ));
    assert!(matches!(
        call.arguments.as_ref(),
        [FirCallArgument::Expression {
            parameter: 0,
            conversion: None,
            ..
        }]
    ));
}
