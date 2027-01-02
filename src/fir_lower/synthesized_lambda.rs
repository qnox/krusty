//! Lambda literals that compiler plugins produce. A plugin's lambda is the same common IR as a
//! source literal, so it is declared and finalized with a source literal's facts: it can be spliced
//! at an inline call, and its classes and variables are named from the enclosing declaration.

use crate::fir::{BodyOwnerId, FirBody, OriginId, ResolvedModuleIndex};
use crate::ir::{
    EnclosingDeclaration, ExprId, FnParamInfo, IrExpr, IrFile, IrFunction, IrLambdaForm,
    IrLocalClassNameProvenance, IrLocalClassNameRoot, IrLocalClassOwner, IrModuleSource,
    IrParameterIdentity, IrTypeOp,
};
use crate::types::{Ty, Visibility};

use super::dependency_templates::DependencyTemplateCache;
use super::inlining::splice_immediate_lambda;
use super::{
    create_lambda_expression, finalize_lambda_bodies, record_lambda_origin,
    record_lambda_provenance, BodyLowering, BodyScopes, FirLoweringFailure, LambdaBodySpec,
    LambdaExprSpec, LambdaOriginSpec,
};

/// Where a plugin's lambda is written, and what its implementation function takes and returns.
pub(crate) struct SynthesizedLambdaDeclaration {
    pub name: String,
    /// The captured values first, then the lambda's own parameters.
    pub params: Vec<Ty>,
    pub identities: Vec<IrParameterIdentity>,
    pub ret: Ty,
    /// The classifier whose member the enclosing declaration is.
    pub lexical_owner: Option<IrLocalClassOwner>,
    pub enclosing_name: String,
    /// How many plugin lambdas enclose this one.
    pub parent_lambdas: usize,
    /// How the enclosing declaration's own class is named, when it is a source lambda.
    pub enclosing_lambda: Option<IrLocalClassNameProvenance>,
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
        lexical_owner,
        enclosing_name,
        parent_lambdas,
        enclosing_lambda,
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
            enhanced_result: false,
            result_spelling: Default::default(),
        },
    );
    // A lambda written in a lambda is numbered within that lambda's class.
    let (lexical_owner, segments, parents) = match enclosing_lambda {
        Some(enclosing) => {
            let mut segments = enclosing.segments.into_vec();
            segments.extend(enclosing.ordinal.map(|ordinal| ordinal.to_string()));
            let mut parents = enclosing.parents.into_vec();
            parents.push(EnclosingDeclaration::Lambda);
            (enclosing.lexical_owner, segments, parents)
        }
        None => {
            let mut parents = vec![EnclosingDeclaration::Function(enclosing_name.clone())];
            parents.extend(std::iter::repeat_n(
                EnclosingDeclaration::Lambda,
                parent_lambdas,
            ));
            (lexical_owner, vec![enclosing_name], parents)
        }
    };
    let ordinal = ir.next_local_class_name_ordinal(
        IrLocalClassNameRoot::Source(source),
        lexical_owner,
        &segments,
    );
    let provenance = IrLocalClassNameProvenance {
        source: IrLocalClassNameRoot::Source(source),
        lexical_owner,
        segments: segments.into_boxed_slice(),
        ordinal: Some(ordinal),
        parents: parents.into_boxed_slice(),
    };
    record_lambda_provenance(ir, function, Some(provenance), Vec::new(), Vec::new());
    function
}

/// A literal that is expanded where it is invoked writes no class, so it takes no ordinal from the
/// lambdas declared beside it. Called before the lambda it now stands in is named, which takes the
/// implementation ordinal answered here.
pub(crate) fn release_expanded_lambda_name(ir: &mut IrFile, invocation: ExprId) -> Option<u32> {
    let IrExpr::InvokeFunction { func, .. } = ir.expr(invocation) else {
        return None;
    };
    let func = *func;
    let IrExpr::Lambda { impl_fn, .. } = *ir.expr(func) else {
        return None;
    };
    ir.callable_reference_provenance.remove(&func);
    let origin = ir.lambda_origins.get_mut(&impl_fn)?;
    origin.class_provenance = None;
    let ordinal = origin.implementation_ordinal;
    // Nor does it take a place among the callables lifted out of the enclosing declaration.
    ir.flatten_inlined_immediate_lambda(impl_fn);
    Some(ordinal)
}

/// Expand the invocation of a lambda literal inside the body of a declared plugin lambda, as a
/// source body's immediately invoked literal is expanded. `values` is how many value slots the
/// body already reads.
pub(crate) fn expand_synthesized_invocation(
    ir: &mut IrFile,
    invocation: ExprId,
    values: u32,
    origin: OriginId,
) -> Result<(), FirLoweringFailure> {
    let &IrExpr::InvokeFunction { ret, .. } = ir.expr(invocation) else {
        unreachable!("only an invocation is expanded");
    };
    // The plugin's lambda has no checked body: the expansion reads only common IR.
    let body = FirBody::new(BodyOwnerId::from_raw(0));
    let index = ResolvedModuleIndex::default();
    let mut templates = DependencyTemplateCache::default();
    let mut lowering = BodyLowering::new(
        &body,
        &index,
        ir,
        false,
        BodyScopes {
            capture_slots: Default::default(),
            local_callable_scopes: Vec::new(),
            published_local_callables: Default::default(),
        },
        &mut templates,
    );
    lowering.next_temporary = values;
    splice_immediate_lambda(&mut lowering, invocation, origin, true)?;
    // The invocation keeps the type its function type declares, not the body's narrower one.
    let expanded = ir.expr(invocation).clone();
    let expanded = ir.add_expr(expanded);
    ir.copy_types(invocation, expanded);
    ir.copy_position(invocation, expanded);
    ir.exprs[invocation as usize] = IrExpr::type_op(IrTypeOp::ImplicitCoercion, expanded, ret);
    ir.set_logical_type(invocation, ret);
    Ok(())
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
