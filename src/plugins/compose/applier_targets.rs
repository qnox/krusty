//! The applier scheme kotlinc's `ComposableTargetAnnotationsTransformer` infers for a composable
//! function that takes composable lambdas, which it records as `@ComposableInferredTarget`.
//!
//! A scheme names the applier the function's own calls need and the one each composable lambda
//! parameter's calls need. Calling a lambda parameter, or passing it to a function whose scheme
//! binds that parameter to its own applier, makes the lambda need the caller's applier. Appliers
//! that must be the same share a number (`[0[0][_]]`); one nothing constrains is open (`_`). The
//! pass compiles only calls within one file and no explicit target, so every applier is a
//! variable and the inference is unification over them.
//!
//! A library composable that kotlinc compiled with a scheme binds the appliers it names. Its own
//! applier is a concrete one (`androidx.compose.ui.UiComposable`), which the calling function
//! takes too and kotlinc records as `@ComposableTarget(applier = ...)`.

use crate::fx_hash::HashMap;
use crate::ir::FunId;
use crate::types::TypeName;

/// What a function's body does with its composable lambda parameters.
pub(super) struct TargetConstraints {
    /// The function's composable lambda parameters, by parameter index, in order.
    pub(super) lambdas: Vec<u32>,
    /// The lambda parameters the body calls.
    pub(super) invoked: Vec<u32>,
    /// The calls of the file's functions the body passes lambda parameters to, or only makes.
    pub(super) calls: Vec<LambdaCall>,
    /// The concrete applier of each library composable the body calls that is compiled with one.
    pub(super) appliers: Vec<TypeName>,
    /// Target markers on a single declaration jointly constrain its callers.
    pub(super) markers: Vec<TypeName>,
}

/// A call of a function of the same file that is passed lambda parameters.
pub(super) struct LambdaCall {
    pub(super) callee: FunId,
    /// Each passed lambda: the callee's parameter it is passed to, and the caller's own parameter.
    pub(super) arguments: Vec<(u32, u32)>,
}

/// A function's scheme: its own applier, then each lambda parameter's, numbered by shared
/// applier, or `None` for an open one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Scheme {
    target: Option<u32>,
    parameters: Vec<Option<u32>>,
    /// The concrete applier the function's own calls need, which `@ComposableTarget` records.
    applier: Vec<TypeName>,
}

/// Why a function's scheme cannot be inferred yet.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Unsupported {
    /// The function calls itself, or a function whose scheme depends on its own.
    Recursion(FunId),
    /// A function with composable lambda parameters whose own applier is a concrete one, which
    /// kotlinc records in a scheme this inference does not spell.
    ConcreteWithLambdas(FunId),
    /// A function whose own library calls, or the functions of the file it calls, need more than
    /// one concrete applier, which kotlinc reports as a mismatch.
    ConflictingAppliers(FunId),
}

impl Scheme {
    /// The `@ComposableInferredTarget` scheme string, when inference bound anything; kotlinc
    /// annotates only a scheme it changed from the declared all-open one.
    pub(super) fn inferred(&self) -> Option<String> {
        if !self.applier.is_empty() {
            return None;
        }
        if self.target.is_none() && self.parameters.iter().all(Option::is_none) {
            return None;
        }
        let item = |item: Option<u32>| item.map_or_else(|| "_".to_string(), |n| n.to_string());
        let parameters = self
            .parameters
            .iter()
            .map(|&parameter| format!("[{}]", item(parameter)))
            .collect::<String>();
        Some(format!("[{}{parameters}]", item(self.target)))
    }

    /// The `@ComposableTarget` applier, when the function's own calls need a concrete one.
    pub(super) fn appliers(&self) -> &[TypeName] {
        &self.applier
    }
}

/// The scheme of every function in `functions`, or the first function found to need its own
/// scheme while it is inferred (a recursive call).
pub(super) fn infer(
    functions: &HashMap<FunId, TargetConstraints>,
) -> Result<HashMap<FunId, Scheme>, Unsupported> {
    let appliers = concrete_appliers(functions)?;
    let mut schemes = HashMap::default();
    let mut order = functions.keys().copied().collect::<Vec<_>>();
    order.sort_unstable();
    for function in order {
        scheme_of(
            function,
            functions,
            &appliers,
            &mut schemes,
            &mut Vec::new(),
        )?;
    }
    Ok(schemes)
}

/// The concrete applier each function's own calls need: the one a library callee binds, or the
/// one a function of the file it calls needs, to a fixed point so that a cycle of calls shares it.
/// A function whose calls need two different appliers is refused, whichever is met first.
fn concrete_appliers(
    functions: &HashMap<FunId, TargetConstraints>,
) -> Result<HashMap<FunId, Vec<TypeName>>, Unsupported> {
    let mut order = functions.keys().copied().collect::<Vec<_>>();
    order.sort_unstable();
    let mut appliers: HashMap<FunId, Vec<TypeName>> = HashMap::default();
    loop {
        let mut changed = false;
        for &function in &order {
            let constraints = &functions[&function];
            let mut required = Vec::new();
            for group in constraints
                .calls
                .iter()
                .filter_map(|call| appliers.get(&call.callee).map(Vec::as_slice))
                .chain(constraints.appliers.iter().map(std::slice::from_ref))
                .chain(std::iter::once(constraints.markers.as_slice()))
            {
                if group.is_empty() {
                    continue;
                }
                if !required.is_empty() && required != group {
                    return Err(Unsupported::ConflictingAppliers(function));
                }
                required = group.to_vec();
            }
            if !required.is_empty() && appliers.get(&function) != Some(&required) {
                appliers.insert(function, required);
                changed = true;
            }
        }
        if !changed {
            return Ok(appliers);
        }
    }
}

fn scheme_of(
    function: FunId,
    functions: &HashMap<FunId, TargetConstraints>,
    appliers_of: &HashMap<FunId, Vec<TypeName>>,
    schemes: &mut HashMap<FunId, Scheme>,
    inferring: &mut Vec<FunId>,
) -> Result<Scheme, Unsupported> {
    if let Some(scheme) = schemes.get(&function) {
        return Ok(scheme.clone());
    }
    if inferring.contains(&function) {
        return Err(Unsupported::Recursion(function));
    }
    let constraints = &functions[&function];
    inferring.push(function);
    // Node 0 is the function's applier, node 1 + i its lambda `i`'s.
    let mut appliers = Appliers::new(1 + constraints.lambdas.len());
    let node = |parameter: u32| {
        1 + constraints
            .lambdas
            .iter()
            .position(|&lambda| lambda == parameter)
            .expect("a constrained parameter is a lambda")
    };
    for &parameter in &constraints.invoked {
        appliers.union(0, node(parameter));
    }
    let applier = appliers_of.get(&function).cloned().unwrap_or_default();
    for call in &constraints.calls {
        // A call that passes nothing on constrains only the applier, which a call of the function
        // itself does not change.
        if call.arguments.is_empty() && inferring.contains(&call.callee) {
            continue;
        }
        let callee = scheme_of(call.callee, functions, appliers_of, schemes, inferring)?;
        // A fresh instance of the callee's scheme: its applier is the caller's, and each lambda
        // passed needs what the callee binds that parameter to.
        let mut instance = HashMap::default();
        let mut instantiate = |appliers: &mut Appliers, number: u32| {
            *instance.entry(number).or_insert_with(|| appliers.fresh())
        };
        if let Some(target) = callee.target {
            let target = instantiate(&mut appliers, target);
            appliers.union(0, target);
        }
        for &(callee_parameter, parameter) in &call.arguments {
            let callee_lambda = functions[&call.callee]
                .lambdas
                .iter()
                .position(|&lambda| lambda == callee_parameter)
                .expect("a lambda is passed to a lambda parameter");
            if let Some(number) = callee.parameters[callee_lambda] {
                let bound = instantiate(&mut appliers, number);
                appliers.union(node(parameter), bound);
            }
        }
    }
    inferring.pop();
    if !applier.is_empty() && !constraints.lambdas.is_empty() {
        return Err(Unsupported::ConcreteWithLambdas(function));
    }
    let roots = (0..=constraints.lambdas.len())
        .map(|item| appliers.find(item))
        .collect::<Vec<_>>();
    let mut numbers = HashMap::default();
    let mut item = |root: usize| {
        if roots.iter().filter(|&&other| other == root).count() < 2 {
            return None;
        }
        let next = numbers.len() as u32;
        Some(*numbers.entry(root).or_insert(next))
    };
    let target = item(roots[0]);
    let parameters = roots[1..].iter().map(|&root| item(root)).collect();
    let scheme = Scheme {
        target,
        parameters,
        applier,
    };
    schemes.insert(function, scheme.clone());
    Ok(scheme)
}

/// Union-find over appliers.
struct Appliers {
    parents: Vec<usize>,
}

impl Appliers {
    fn new(count: usize) -> Self {
        Self {
            parents: (0..count).collect(),
        }
    }

    fn fresh(&mut self) -> usize {
        self.parents.push(self.parents.len());
        self.parents.len() - 1
    }

    fn find(&mut self, item: usize) -> usize {
        let parent = self.parents[item];
        if parent == item {
            return item;
        }
        let root = self.find(parent);
        self.parents[item] = root;
        root
    }

    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.parents[a.max(b)] = a.min(b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn constraints(
        lambdas: &[u32],
        invoked: &[u32],
        calls: &[(FunId, &[(u32, u32)])],
    ) -> TargetConstraints {
        TargetConstraints {
            lambdas: lambdas.to_vec(),
            invoked: invoked.to_vec(),
            appliers: Vec::new(),
            markers: Vec::new(),
            calls: calls
                .iter()
                .map(|&(callee, arguments)| LambdaCall {
                    callee,
                    arguments: arguments.to_vec(),
                })
                .collect(),
        }
    }

    /// The schemes kotlinc 2.4.21 annotated these declarations with.
    #[test]
    fn schemes_match_kotlinc() {
        let functions = [
            // Box(content) { content() }
            (0, constraints(&[0], &[0], &[])),
            // P(content) {}
            (1, constraints(&[0], &[], &[])),
            // Q(a, b) { a(); b() }
            (2, constraints(&[0, 1], &[0, 1], &[])),
            // R(a, b) { a() }
            (3, constraints(&[0, 1], &[0], &[])),
            // S(a) { Box(a) }
            (4, constraints(&[0], &[], &[(0, &[(0, 0)])])),
            // W(a, b) { R(b, a) }
            (5, constraints(&[0, 1], &[], &[(3, &[(0, 1), (1, 0)])])),
            // U(a) { P(a) }
            (6, constraints(&[0], &[], &[(1, &[(0, 0)])])),
            // X(a, b) { R(b, a); a() }
            (7, constraints(&[0, 1], &[0], &[(3, &[(0, 1), (1, 0)])])),
        ]
        .into_iter()
        .collect::<HashMap<_, _>>();
        let schemes = infer(&functions).expect("no recursion");
        let inferred = |function: FunId| schemes[&function].inferred();
        assert_eq!(inferred(0).as_deref(), Some("[0[0]]"));
        assert_eq!(inferred(1), None);
        assert_eq!(inferred(2).as_deref(), Some("[0[0][0]]"));
        assert_eq!(inferred(3).as_deref(), Some("[0[0][_]]"));
        assert_eq!(inferred(4).as_deref(), Some("[0[0]]"));
        assert_eq!(inferred(5).as_deref(), Some("[0[_][0]]"));
        assert_eq!(inferred(6), None);
        assert_eq!(inferred(7).as_deref(), Some("[0[0][0]]"));
    }

    /// `Screen() { Host { Leaf() } }` with `Host` compiled with `my.Applier`, `Outer() { Screen() }`,
    /// and `Plain() {}`: the callers take the applier, and the function without a call of one keeps
    /// no scheme.
    #[test]
    fn a_concrete_applier_reaches_the_callers_of_its_functions() {
        let with_applier = |calls: &[(FunId, &[(u32, u32)])]| TargetConstraints {
            appliers: vec![crate::types::type_name("my/Applier")],
            ..constraints(&[], &[], calls)
        };
        let functions = [
            (0, with_applier(&[])),
            (1, constraints(&[], &[], &[(0, &[])])),
            (2, constraints(&[], &[], &[])),
        ]
        .into_iter()
        .collect::<HashMap<_, _>>();
        let schemes = infer(&functions).expect("no recursion");
        assert_eq!(
            schemes[&0].appliers(),
            &[crate::types::type_name("my/Applier")]
        );
        assert_eq!(
            schemes[&1].appliers(),
            &[crate::types::type_name("my/Applier")]
        );
        assert!(schemes[&2].appliers().is_empty());
        assert_eq!(schemes[&0].inferred(), None);
    }

    /// `A` calls a library composable with `my.Applier` and `B`; `B` calls `A`: both need it,
    /// whichever the inference meets first.
    #[test]
    fn a_concrete_applier_crosses_a_cycle_of_calls() {
        let functions = [
            (
                0,
                TargetConstraints {
                    appliers: vec![crate::types::type_name("my/Applier")],
                    ..constraints(&[], &[], &[(1, &[])])
                },
            ),
            (1, constraints(&[], &[], &[(0, &[])])),
            (2, constraints(&[], &[], &[(1, &[])])),
        ]
        .into_iter()
        .collect::<HashMap<_, _>>();
        let schemes = infer(&functions).expect("no lambda is passed around the cycle");
        for function in 0..3 {
            assert_eq!(
                schemes[&function].appliers(),
                &[crate::types::type_name("my/Applier")],
                "{function}"
            );
        }
    }

    #[test]
    fn a_function_with_lambdas_and_a_concrete_applier_is_unsupported() {
        let functions = [(
            0,
            TargetConstraints {
                appliers: vec![crate::types::type_name("my/Applier")],
                ..constraints(&[0], &[], &[])
            },
        )]
        .into_iter()
        .collect::<HashMap<_, _>>();
        assert_eq!(infer(&functions), Err(Unsupported::ConcreteWithLambdas(0)));
    }

    #[test]
    fn a_recursive_call_is_reported() {
        let functions = [(0, constraints(&[0], &[], &[(0, &[(0, 0)])]))]
            .into_iter()
            .collect::<HashMap<_, _>>();
        assert_eq!(infer(&functions), Err(Unsupported::Recursion(0)));
    }

    /// A function calling library composables with two different appliers, or calling a function
    /// of the file that needs another than its own, is a mismatch whichever call comes first.
    #[test]
    fn conflicting_concrete_appliers_are_refused() {
        let with_appliers =
            |appliers: &[&str], calls: &[(FunId, &[(u32, u32)])]| TargetConstraints {
                appliers: appliers
                    .iter()
                    .map(|applier| crate::types::type_name(applier))
                    .collect(),
                ..constraints(&[], &[], calls)
            };
        let own = [(0, with_appliers(&["a/One", "b/Two"], &[]))]
            .into_iter()
            .collect::<HashMap<_, _>>();
        assert_eq!(infer(&own), Err(Unsupported::ConflictingAppliers(0)));
        let callees = [
            (0, with_appliers(&["a/One"], &[])),
            (1, with_appliers(&["b/Two"], &[])),
            (2, with_appliers(&[], &[(0, &[]), (1, &[])])),
        ]
        .into_iter()
        .collect::<HashMap<_, _>>();
        assert_eq!(infer(&callees), Err(Unsupported::ConflictingAppliers(2)));
        let same = [
            (0, with_appliers(&["a/One", "a/One"], &[])),
            (1, with_appliers(&["a/One"], &[(0, &[])])),
        ]
        .into_iter()
        .collect::<HashMap<_, _>>();
        assert_eq!(
            infer(&same).expect("one applier")[&1].appliers(),
            &[crate::types::type_name("a/One")]
        );
    }
}
