//! Lambda literals that compiler plugins produce. A plugin's lambda is the same common IR as a
//! source literal, so it is declared and finalized with a source literal's facts: it can be spliced
//! at an inline call, and its classes and variables are named from the enclosing declaration.

use crate::fir::OriginId;
use crate::ir::{
    EnclosingDeclaration, ExprId, FnParamInfo, IrFile, IrFunction, IrLambdaForm,
    IrLocalClassNameProvenance, IrLocalClassNameRoot, IrModuleSource, IrParameterIdentity,
};
use crate::types::{Ty, Visibility};

use super::{
    create_lambda_expression, finalize_lambda_bodies, next_local_class_name_ordinal,
    record_lambda_origin, record_lambda_provenance, FirLoweringFailure, LambdaBodySpec,
    LambdaExprSpec, LambdaOriginSpec,
};

/// Where a plugin's lambda is written, and what its implementation function takes and returns.
pub(crate) struct SynthesizedLambdaDeclaration {
    pub name: String,
    /// The captured values first, then the lambda's own parameters.
    pub params: Vec<Ty>,
    pub identities: Vec<IrParameterIdentity>,
    pub ret: Ty,
    pub enclosing_name: String,
    /// How many plugin lambdas enclose this one.
    pub parent_lambdas: usize,
    pub source: IrModuleSource,
}

/// The implementation function of a plugin's lambda, whose body is not yet set.
pub(crate) fn declare_synthesized_lambda(
    ir: &mut IrFile,
    declaration: SynthesizedLambdaDeclaration,
) -> u32 {
    let SynthesizedLambdaDeclaration {
        name,
        params,
        identities,
        ret,
        enclosing_name,
        parent_lambdas,
        source,
    } = declaration;
    let param_count = params.len();
    let function = ir.add_fun(IrFunction {
        name,
        params,
        ret,
        body: None,
        is_static: true,
        dispatch_receiver: None,
        param_checks: vec![None; param_count],
    });
    ir.set_method_visibility(function, Visibility::Private);
    ir.facts_mut(function).params = Some(FnParamInfo::identities(identities));
    record_lambda_origin(
        ir,
        function,
        LambdaOriginSpec {
            lexical_owner: None,
            enclosing_name: enclosing_name.clone(),
            binding_name: None,
            implementation_name: enclosing_name.clone(),
            receiver_parameter: None,
            label: None,
            form: IrLambdaForm::Literal,
            explicit_suspend: false,
            restricted_receiver: false,
        },
    );
    let segments = vec![enclosing_name.clone()];
    let ordinal =
        next_local_class_name_ordinal(ir, IrLocalClassNameRoot::Source(source), None, &segments);
    let mut parents = Vec::with_capacity(1 + parent_lambdas);
    parents.push(EnclosingDeclaration::Function(enclosing_name));
    parents.extend(std::iter::repeat_n(
        EnclosingDeclaration::Lambda,
        parent_lambdas,
    ));
    let provenance = IrLocalClassNameProvenance {
        source: IrLocalClassNameRoot::Source(source),
        lexical_owner: None,
        segments: segments.into_boxed_slice(),
        ordinal: Some(ordinal),
        parents: parents.into_boxed_slice(),
    };
    record_lambda_provenance(ir, function, Some(provenance), Vec::new(), Vec::new());
    function
}

/// The body of a declared plugin lambda and the values its expression captures.
pub(crate) struct SynthesizedLambdaBody {
    pub function: u32,
    pub roots: Vec<ExprId>,
    pub result: Ty,
    pub implicit_return: bool,
    pub unit_as_value: bool,
    pub origin: OriginId,
    pub arity: u8,
    pub captures: Vec<ExprId>,
}

/// Set the body of a declared plugin lambda and build the lambda expression over it.
pub(crate) fn finish_synthesized_lambda(
    ir: &mut IrFile,
    body: SynthesizedLambdaBody,
) -> Result<ExprId, FirLoweringFailure> {
    let inline_body = finalize_lambda_bodies(
        ir,
        LambdaBodySpec {
            function: body.function,
            roots: body.roots,
            result: body.result,
            implicit_return: body.implicit_return,
            unit_as_value: body.unit_as_value,
            origin: body.origin,
        },
    )?;
    ir.record_lambda_exit(inline_body);
    let own_parameters_from = body.captures.len() as u32;
    Ok(create_lambda_expression(
        ir,
        LambdaExprSpec {
            function: body.function,
            arity: body.arity,
            captures: body.captures,
            inline_body,
            own_parameters_from,
            inferred_result: Some(body.result),
        },
    ))
}
