//! The source form common IR records for a string concatenation beside its flattened parts.

use super::lower_single_source;
use crate::ir::{IrConcatForm, IrConcatStep, IrConst, IrExpr};

/// The form of the one source concatenation `source` declares.
fn concatenation_form(source: &str, name: &str) -> IrConcatForm {
    let ir = lower_single_source(source, name);
    let forms = ir
        .exprs
        .iter()
        .filter_map(|node| match node {
            IrExpr::StringConcat(_, form) => Some(form.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    let [form] = <[_; 1]>::try_from(forms).expect("one concatenation");
    form
}

#[test]
fn a_nullable_receiver_addition_is_the_string_extension() {
    assert_eq!(
        concatenation_form(
            "fun concat(left: String?, right: String?): String = left + right\n",
            "NullablePlus",
        ),
        IrConcatForm::Source(vec![
            IrConcatStep::Part(0),
            IrConcatStep::Part(1),
            IrConcatStep::Plus {
                operator: true,
                nullable_receiver: true,
                inline_dependency: None,
            },
        ]),
    );
}

#[test]
fn folded_constants_keep_the_operands_the_source_wrote() {
    assert_eq!(
        concatenation_form(
            "fun mixed(a: Int): String = \"a\" + 1 + a\n",
            "FoldedConstants",
        ),
        IrConcatForm::Source(vec![
            IrConcatStep::Constant(IrConst::String("a".into())),
            IrConcatStep::Constant(IrConst::Int(1)),
            IrConcatStep::Plus {
                operator: true,
                nullable_receiver: false,
                inline_dependency: None,
            },
            IrConcatStep::Part(1),
            IrConcatStep::Plus {
                operator: true,
                nullable_receiver: false,
                inline_dependency: None,
            },
        ]),
    );
}

#[test]
fn an_absorbed_to_string_call_stays_a_step() {
    assert_eq!(
        concatenation_form(
            "fun shown(a: Any?): String = \"v=\" + a.toString()\n",
            "AbsorbedToString",
        ),
        IrConcatForm::Source(vec![
            IrConcatStep::Constant(IrConst::String("v=".into())),
            IrConcatStep::Part(1),
            IrConcatStep::NullableToString {
                inline_dependency: None
            },
            IrConcatStep::Plus {
                operator: true,
                nullable_receiver: false,
                inline_dependency: None,
            },
        ]),
    );
}

#[test]
fn a_long_addition_chain_is_recorded_whole() {
    let operands = 400;
    let chain = vec!["a"; operands].join(" + ");
    let mut steps = vec![IrConcatStep::Part(0)];
    for part in 1..operands {
        steps.push(IrConcatStep::Part(part as u32));
        steps.push(IrConcatStep::Plus {
            operator: true,
            nullable_receiver: false,
            inline_dependency: None,
        });
    }
    assert_eq!(
        concatenation_form(
            &format!("fun long(a: String): String = {chain}\n"),
            "LongChain"
        ),
        IrConcatForm::Source(steps),
    );
}
