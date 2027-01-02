//! A composable function without a body, an interface member or an `abstract fun`: the transform
//! gives it the composer parameters and its key annotation, since it has no group to place and
//! nothing to skip.

use super::declarations::{Declaration, FunctionNames};
use super::{ParameterStability, RestartableFunction, TrackedParameter};
use crate::diag::kotlinc_offsets::Utf16Offsets;
use crate::ir::IrFile;
use crate::plugins::compose::durable_keys::KeyPath;
use crate::plugins::compose::ComposeOptions;
use crate::plugins::PluginSourceView;

/// What the file contributes to a declaration's key and offsets.
pub(super) struct Context<'a> {
    pub(super) source: &'a PluginSourceView<'a>,
    pub(super) positions: &'a Utf16Offsets,
    pub(super) package: &'a str,
    pub(super) options: &'a ComposeOptions,
}

/// The facts of the bodiless `declaration`. `values` is what kotlinc infers of each tracked
/// value's type, and the composable arity of each declared parameter, the receiver first.
pub(super) fn function(
    ir: &IrFile,
    declaration: &Declaration,
    context: &Context<'_>,
    values: (&[Result<ParameterStability, &'static str>], &[Option<u32>]),
) -> RestartableFunction {
    let (stabilities, lambdas) = values;
    let names = FunctionNames::of(ir, declaration, context.package, lambdas, None);
    let key = KeyPath {
        signature: &names.signature,
        package: context.package,
        file_name: context.source.file_name,
        within: None,
        class: declaration
            .member
            .as_ref()
            .map(|member| member.simple.as_str()),
        property: None,
    }
    .key();
    // The declaration's own span is all kotlinc's `@FunctionKeyMeta` records of it.
    let span = declaration.signature_span;
    let offsets = (
        context.positions.unit(span.lo) as i32,
        context.positions.unit(span.hi) as i32,
    );
    let receiver = usize::from(declaration.receiver.is_some());
    let parameters = declaration
        .params
        .iter()
        .enumerate()
        .map(|(index, (name, ty))| TrackedParameter {
            name: name.clone(),
            ty: *ty,
            used: false,
            default: None,
            lambda: lambdas[index + receiver],
            vararg_key: None,
            stability: stabilities[index + receiver].unwrap_or(ParameterStability::Undecided),
        })
        .chain(declaration.member.as_ref().map(|member| TrackedParameter {
            name: "tmp0_rcvr".to_string(),
            ty: member.receiver,
            used: false,
            default: None,
            lambda: None,
            vararg_key: None,
            stability: ParameterStability::Undecided,
        }))
        .collect();
    RestartableFunction {
        function: declaration.function,
        restartable: false,
        replace_group: false,
        bodiless: true,
        inline: false,
        key,
        offsets,
        source_information: None,
        trace: None,
        key_meta: context.options.function_key_meta,
        inferred_target: None,
        applier_target: None,
        opening_line: 0,
        declaration_line: 0,
        closing_line: 0,
        parameters,
        receiver: declaration.receiver.is_some(),
        dispatch: declaration.member.is_some(),
        calls: Vec::new(),
        branches: Vec::new(),
        lifting: None,
    }
}
