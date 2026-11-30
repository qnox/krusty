//! Where a classpath inline callee's compiled body places the literal lambdas a call binds to its
//! inline parameters.
//!
//! kotlinc's method inliner places an inline lambda wherever the body uses it: an `invoke` of it
//! becomes its body in the caller's frame, and a lambda the body hands to an anonymous object's
//! constructor runs in the regenerated object's method instead. The callee's declaration says
//! neither (`crossinline` allows both), so the answer is read from the compiled body.

use krusty::ir::InlineLambdaPlacement;
use krusty::jvm::inline::MethodBodies;
use krusty::jvm::inliner::{lambda_placements, Binding, Parameter, Parameters};
use krusty::jvm::method_node::{Category, MethodNode};

const ACC_STATIC: u16 = 0x0008;

/// One compiled inline body: `owner.name descriptor`, an instance method when `receiver`.
pub(crate) struct InlineBody<'a> {
    pub(crate) owner: &'a str,
    pub(crate) name: &'a str,
    pub(crate) descriptor: &'a str,
    pub(crate) receiver: bool,
}

impl InlineBody<'_> {
    /// Where the body places the call's arguments at `lambdas`, positions among the descriptor's
    /// parameters. `Err` is why a body is unavailable or uses a lambda some other way, for the
    /// caller's own diagnostic.
    pub(crate) fn placements(
        &self,
        bodies: &dyn MethodBodies,
        lambdas: &[usize],
    ) -> Result<Vec<InlineLambdaPlacement>, String> {
        let Self {
            owner,
            name,
            descriptor,
            receiver,
        } = *self;
        let body = bodies
            .body(owner, name, descriptor)
            .ok_or_else(|| "the body is not on the classpath".to_string())?;
        let access = if receiver { 0 } else { ACC_STATIC };
        let node = MethodNode::read(access, name, descriptor, &body)
            .map_err(|error| format!("{error:?}"))?;
        let parameters = bound_parameters(descriptor, receiver, lambdas)
            .ok_or_else(|| "a malformed descriptor".to_string())?;
        lambda_placements(&node, &parameters, lambdas.len(), &bodies)
    }
}

/// The callee's parameters, `this` first when it has one, with the argument at each of `lambdas`
/// bound to its inline lambda.
fn bound_parameters(descriptor: &str, receiver: bool, lambdas: &[usize]) -> Option<Parameters> {
    let arguments = krusty::jvm::bytecode_passes::descriptors::argument_types(descriptor)?;
    let receiver = receiver.then_some(Parameter {
        category: Category::Reference,
        binding: Binding::Temporary,
    });
    let parameters = receiver
        .into_iter()
        .chain(
            arguments
                .iter()
                .enumerate()
                .map(|(position, argument)| Parameter {
                    category: Category::of_descriptor(argument),
                    binding: match lambdas.iter().position(|&lambda| lambda == position) {
                        Some(lambda) => Binding::Lambda(lambda),
                        None => Binding::Temporary,
                    },
                }),
        )
        .collect();
    Some(Parameters {
        parameters,
        captured: Vec::new(),
        capture_owners: Vec::new(),
        non_inline_suspend: Vec::new(),
    })
}
