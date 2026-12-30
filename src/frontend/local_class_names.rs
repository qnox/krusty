//! Backend-neutral naming provenance for classes a file declares locally.
//!
//! kotlinc names every local class, anonymous object, lambda, callable reference and suspend
//! continuation in ONE walk over the file (`InventNamesForLocalClasses`), before any of them is
//! lowered: a lambda compiled through `invokedynamic` still takes its position in the sequence even
//! though no class is ever written for it. This module is that walk, over the source tree.
//!
//! This pass records exact source ownership, named lexical segments, and generated-artifact
//! ordinals. It deliberately does not know a file facade or a target separator. A backend combines
//! this contract with its physical owner and naming rules.
//!
//! What the walk visits mirrors kotlinc's tree at that phase rather than the source spelling alone:
//! - A suspend function reserves the first position of its own chain for its continuation, ahead of
//!   anything its body declares.
//! - A delegated property reserves one position before its delegate expression is walked, and each
//!   of its accessors then takes one: a member accessor through the property reference kotlinc
//!   passes to `getValue`/`setValue`, a local one as an accessor function without a source name.
//! - A constructor contributes no name, so what its parameters, delegation and `init` blocks declare
//!   is numbered in the class's own chain. An anonymous object's super-constructor arguments are
//!   numbered in the chain the object was written in, after the object itself.
//! - A field adds no name, so an interface delegate (`$$delegate_N`) is numbered in its class's
//!   chain.
//! - Temporaries (`for` iterators, destructuring containers, a local delegate's storage) contribute
//!   nothing.

use crate::fx_hash::{HashMap, HashSet};

use crate::ast::{
    AnonymousEnclosingFunction, ClassDecl, ClassInit, CtorDelegation, Decl, DeclId, Expr, ExprId,
    File, FunBody, FunDecl, LocalClassNameProvenance, PropDecl, Stmt, StmtId,
};
use crate::enclosing_declarations::EnclosingDeclaration::{
    self, EnumEntry, Function, Getter, InstanceInitializer, Lambda, MemberInitializer, Setter,
    StaticInitializer,
};

/// The names one walk invents for a file's local nodes.
#[derive(Default)]
pub(super) struct InventedLocalNames {
    /// Local/anonymous declaration → its target-neutral lexical provenance.
    pub classes: HashMap<DeclId, LocalClassNameProvenance>,
    /// Anonymous-object class → the source function that lexically encloses it.
    pub anonymous_enclosing_functions: HashMap<DeclId, AnonymousEnclosingFunction>,
    /// Suspend function → the ordinal its continuation takes in its own chain.
    pub continuations: HashMap<AnonymousEnclosingFunction, u32>,
    /// Callable reference or suspend lambda (each compiled to a class of its own) → its
    /// target-neutral lexical provenance.
    pub references: HashMap<ExprId, LocalClassNameProvenance>,
    /// Each sequence this walk numbered in → its value before the walk numbered anything in it.
    pub sequence_starts: HashMap<Vec<String>, u32>,
    /// Converted function value → the class its conversion compiles to. Only a walk that knows
    /// the resolver's selected conversions records these.
    conversions: HashMap<ExprId, FunctionValueConversionName>,
}

/// The class a function-value conversion (a suspend and/or `Unit` conversion of an arbitrary
/// function value at a call argument) compiles to: its position in the walk's sequences, and its
/// place among the conversions of its innermost enclosing callable, which kotlinc numbers apart.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct FunctionValueConversionName {
    pub provenance: LocalClassNameProvenance,
    pub ordinal: u32,
}

/// A file's generated-class names once resolution has selected its function-value conversions
/// and its contract descriptions. kotlinc names every conversion in the same walk as the lambdas
/// and references around it, so a conversion shifts every later position of its sequence and
/// names what its operand declares. A call that selected the contract intrinsic is lifted into
/// its function's contract description before that walk, so nothing inside it takes a position.
/// `None` when the file has neither: the naming walk's own provenance is then final.
#[derive(Clone, Debug, Default)]
pub(crate) struct SettledGeneratedClassNames {
    pub references: Option<HashMap<ExprId, LocalClassNameProvenance>>,
    pub conversions: HashMap<ExprId, FunctionValueConversionName>,
    /// Local and anonymous classifier → its settled provenance. Their identities are published
    /// with the file's declarations under the naming walk's names; these replace them when the
    /// classes are realized. Empty when the naming walk's names are final.
    pub classes: HashMap<DeclId, LocalClassNameProvenance>,
    /// Each `KCallable.name` read kotlinc replaces by the name it reads.
    pub name_reads: HashMap<ExprId, ReferenceNameRead>,
}

impl SettledGeneratedClassNames {
    /// The provenance of the callable reference or lambda `expression`: the settled walk's when
    /// resolution changed what the walk numbers, else the naming walk's own.
    pub fn reference<'a>(
        &'a self,
        file: &'a File,
        expression: ExprId,
    ) -> Option<&'a LocalClassNameProvenance> {
        match &self.references {
            Some(references) => references.get(&expression),
            None => file.callable_reference_provenance.get(&expression.0),
        }
    }
}

/// Checking used the hoisted lookup path. The retained source shows the name that was written.
pub(super) fn restore_retained_classifier_source_names(mut files: Vec<File>) -> Vec<File> {
    for file in &mut files {
        let locals = file.local_class_decls.values().copied().collect::<Vec<_>>();
        for declaration in locals {
            let Some(source_name) = file
                .hoisted_classifier_source_names
                .get(&declaration)
                .cloned()
            else {
                continue;
            };
            let Decl::Class(class) = file.decl_mut(declaration) else {
                continue;
            };
            class.name = source_name;
        }
    }
    files
}

/// What resolution decided that changes which nodes the naming walk numbers.
pub(crate) struct ResolvedNamingFacts {
    /// The function values resolution converted.
    pub converted: crate::fx_hash::HashSet<ExprId>,
    /// The calls that selected the contract intrinsic `kotlin.contracts.contract`.
    pub contract_descriptions: crate::fx_hash::HashSet<ExprId>,
    /// Each `KCallable.name` read that replaces its reference receiver without creating a class.
    pub name_reads: HashMap<ExprId, (ExprId, ReferenceNameRead)>,
    /// Whether the checked fragment released other declarations' syntax. Such a file still walks
    /// its retained declarations when conversions or contracts renumber them, skipping compacted
    /// siblings whose bodies were dropped.
    pub released_syntax: bool,
}

/// What replaces a `KCallable.name` read of a reference literal: the selected declaration's name,
/// after the value the reference binds, which kotlinc still evaluates for its effects.
#[derive(Clone, Debug)]
pub(crate) struct ReferenceNameRead {
    pub name: Box<str>,
    pub receiver: Option<NameReadReceiver>,
}

/// The value a folded name read evaluates and discards.
#[derive(Clone, Debug)]
pub(crate) enum NameReadReceiver {
    /// The receiver expression written before `::`.
    Expression(ExprId),
    /// The singleton object the reference binds (`Object::member`).
    Singleton(crate::types::TypeName),
}

/// Replay the naming walk of `file` knowing what resolution decided, from the sequence positions
/// its first walk started at. kotlinc names every generated class in one walk after resolution, so
/// the replay names all of them: lambdas, references, conversions, and local and anonymous classes.
pub(crate) fn settle_generated_class_names(
    file: &File,
    resolved: ResolvedNamingFacts,
) -> SettledGeneratedClassNames {
    let name_reads = resolved
        .name_reads
        .iter()
        .map(|(read, (_, replacement))| (*read, replacement.clone()))
        .collect();
    if resolved.converted.is_empty()
        && resolved.contract_descriptions.is_empty()
        && (resolved.name_reads.is_empty() || resolved.released_syntax)
    {
        return SettledGeneratedClassNames {
            name_reads,
            ..SettledGeneratedClassNames::default()
        };
    }
    let mut counters = file.generated_class_sequence_starts.clone();
    let names = walk(file, &mut counters, Some(&resolved));
    SettledGeneratedClassNames {
        references: Some(names.references),
        conversions: names.conversions,
        classes: names.classes,
        name_reads,
    }
}

/// One chain of enclosing names, and the source function it lies in.
#[derive(Clone)]
struct Chain {
    /// Exact source classifier at the target-independent ownership boundary. `None` means file.
    owner: Option<DeclId>,
    /// Stable source identity used only to continue a sequence across bounded reparses.
    counter_owner: String,
    segments: Vec<String>,
    enclosing_function: Option<AnonymousEnclosingFunction>,
    /// The declarations this chain's contents are nested in below `owner` (see
    /// [`LocalClassNameProvenance::parents`]).
    parents: Vec<EnclosingDeclaration>,
}

impl Chain {
    /// The chain of a classifier's own body.
    fn classifier(owner: Option<DeclId>, counter_owner: String) -> Self {
        Self {
            owner,
            counter_owner,
            segments: Vec::new(),
            enclosing_function: None,
            parents: Vec::new(),
        }
    }

    fn named(&self, name: &str) -> Self {
        let mut segments = self.segments.clone();
        segments.push(name.to_string());
        Self {
            owner: self.owner,
            counter_owner: self.counter_owner.clone(),
            segments,
            enclosing_function: self.enclosing_function,
            parents: self.parents.clone(),
        }
    }

    /// This chain inside `declaration`.
    fn inside(mut self, declaration: EnclosingDeclaration) -> Self {
        self.parents.push(declaration);
        self
    }

    fn in_function(mut self, function: AnonymousEnclosingFunction) -> Self {
        self.enclosing_function = Some(function);
        self
    }

    fn counter_key(&self) -> Vec<String> {
        let mut key = Vec::with_capacity(self.segments.len() + 1);
        key.push(self.counter_owner.to_ascii_uppercase());
        key.extend(
            self.segments
                .iter()
                .map(|segment| segment.to_ascii_uppercase()),
        );
        key
    }

    fn provenance(&self, ordinal: Option<u32>) -> LocalClassNameProvenance {
        LocalClassNameProvenance {
            lexical_owner: self.owner,
            segments: self.segments.clone(),
            ordinal,
            parents: self.parents.clone(),
        }
    }
}

enum Child {
    Expr(ExprId),
    Stmt(StmtId),
}

/// How many nested expressions the walk descends between checks of the remaining stack. The walk
/// visits every node the parser admitted, so it must survive the parser's full nesting bound on a
/// small embedder thread like the checker and lowering do.
const EXPRESSION_STACK_CHECK_INTERVAL: u32 = 64;

struct Inventor<'a> {
    file: &'a File,
    counters: &'a mut HashMap<Vec<String>, u32>,
    names: InventedLocalNames,
    expression_depth: u32,
    visited_exprs: HashSet<ExprId>,
    /// What resolution decided, once it has run.
    resolved: Option<&'a ResolvedNamingFacts>,
    /// Conversions numbered so far in each enclosing callable, innermost last.
    conversion_scopes: Vec<u32>,
    /// The innermost local class statement whose body declares each member classifier.
    local_member_classifiers: HashMap<DeclId, StmtId>,
}

/// The member classifiers of local classes, each with the innermost local class statement that
/// declares it: a local class written in a member's body records its own classifiers, which the
/// enclosing local class records too.
fn local_member_classifiers(file: &File) -> HashMap<DeclId, StmtId> {
    let mut statements = file.local_class_nested.iter().collect::<Vec<_>>();
    statements.sort_unstable_by_key(|(statement, members)| {
        (std::cmp::Reverse(members.len()), statement.0)
    });
    statements
        .into_iter()
        .flat_map(|(&statement, members)| members.iter().map(move |&member| (member, statement)))
        // An anonymous object is named where its expression is walked.
        .filter(|&(member, _)| !file.is_anonymous_object_class(member))
        .collect()
}

/// Record the provenance of every local node `file` declares. `counters` carries the per-chain
/// sequences across the declaration units of one file.
pub(super) fn invent(file: &File, counters: &mut HashMap<Vec<String>, u32>) -> InventedLocalNames {
    walk(file, counters, None)
}

fn walk<'a>(
    file: &'a File,
    counters: &'a mut HashMap<Vec<String>, u32>,
    resolved: Option<&'a ResolvedNamingFacts>,
) -> InventedLocalNames {
    let mut inventor = Inventor {
        file,
        counters,
        names: InventedLocalNames::default(),
        expression_depth: 0,
        visited_exprs: HashSet::default(),
        resolved,
        // A script's top-level statements convert in the file's own scope.
        conversion_scopes: vec![0],
        local_member_classifiers: local_member_classifiers(file),
    };
    let file_chain = Chain::classifier(None, "file".to_string());
    for (_, arguments) in &file.file_annotations {
        for &argument in arguments {
            inventor.expr(argument, &file_chain);
        }
    }
    let anonymous = file
        .anonymous_object_classes
        .values()
        .copied()
        .collect::<crate::fx_hash::HashSet<_>>();
    let class_chain = |declaration: DeclId, class: &ClassDecl| Chain {
        owner: Some(declaration),
        counter_owner: format!("class:{}", class.name),
        segments: Vec::new(),
        enclosing_function: None,
        parents: Vec::new(),
    };
    // A `companion { … }` member is hoisted to file level, but the classifier that declared its
    // block stays its lexical owner: what its body declares is named in that class's chain.
    let mut block_chains = HashMap::default();
    for &declaration in &file.decls {
        if let Decl::Class(class) = file.decl(declaration) {
            for member in &class.companion_block_members {
                block_chains.insert(member.declaration, class_chain(declaration, class));
            }
        }
    }
    for &declaration in &file.decls {
        // Compaction prunes stripped anonymous objects from `anonymous_object_classes` while keeping
        // their `DeclId`s in `file.decls` and `local_class_name_provenance`; skip them when
        // re-walking a compacted fragment.
        if anonymous.contains(&declaration)
            || file.is_local_declaration(declaration)
            || (resolved.is_some_and(|resolved| resolved.released_syntax)
                && file.local_class_name_provenance.contains_key(&declaration))
        {
            continue;
        }
        let chain = block_chains.get(&declaration).unwrap_or(&file_chain);
        match file.decl(declaration) {
            Decl::Fun(function) => inventor.function(
                function,
                chain,
                Some(AnonymousEnclosingFunction::TopLevel(declaration)),
            ),
            Decl::Property(property) => inventor.property(property, chain, StaticInitializer),
            Decl::Class(class) => {
                inventor.class_body(declaration, class, &class_chain(declaration, class), false);
            }
        }
    }
    inventor.names
}

impl Inventor<'_> {
    /// The next position of `chain`'s sequence, as a chain one segment longer.
    /// The ordinal a position [`Self::next`] handed out ends with.
    fn ordinal(position: &Chain) -> u32 {
        position
            .segments
            .last()
            .and_then(|ordinal| ordinal.parse().ok())
            .expect("a generated-class position is an ordinal")
    }

    fn next(&mut self, chain: &Chain) -> Chain {
        let key = chain.counter_key();
        let counter = self.counters.entry(key.clone()).or_insert(0);
        self.names.sequence_starts.entry(key).or_insert(*counter);
        *counter += 1;
        let ordinal = *counter;
        chain.named(&ordinal.to_string())
    }

    /// Walk `visit` as one callable whose conversions are numbered apart from its surroundings'.
    fn in_callable(&mut self, visit: impl FnOnce(&mut Self)) {
        self.conversion_scopes.push(0);
        visit(self);
        self.conversion_scopes.pop();
    }

    fn function(
        &mut self,
        function: &FunDecl,
        outer: &Chain,
        identity: Option<AnonymousEnclosingFunction>,
    ) {
        self.in_callable(|inventor| inventor.function_in_scope(function, outer, identity));
    }

    fn function_in_scope(
        &mut self,
        function: &FunDecl,
        outer: &Chain,
        identity: Option<AnonymousEnclosingFunction>,
    ) {
        let mut chain = outer
            .named(&function.name)
            .inside(Function(function.name.clone()));
        if let Some(identity) = identity {
            chain = chain.in_function(identity);
        }
        if function.is_suspend() && !matches!(function.body, FunBody::None) {
            let continuation = self.next(&outer.named(&function.name));
            if let Some(identity) = identity {
                let ordinal = continuation
                    .segments
                    .last()
                    .and_then(|ordinal| ordinal.parse().ok())
                    .expect("a continuation position is an ordinal");
                self.names.continuations.insert(identity, ordinal);
            }
        }
        self.annotation_arguments(&function.annotation_args, &chain);
        self.parameters(&function.params, &chain);
        self.body(&function.body, &chain);
    }

    /// Annotation arguments are checked expressions and can contain classifiers even when they
    /// fail constness checking. Record their lexical ownership before signature publication.
    fn annotation_arguments(&mut self, annotations: &[Vec<ExprId>], chain: &Chain) {
        for &argument in annotations.iter().flatten() {
            self.expr(argument, chain);
        }
    }

    fn parameters(&mut self, parameters: &[crate::ast::Param], chain: &Chain) {
        for parameter in parameters {
            self.annotation_arguments(&parameter.annotation_args, chain);
            if let Some(default) = parameter.default {
                self.expr(default, chain);
            }
        }
    }

    fn body(&mut self, body: &FunBody, chain: &Chain) {
        match body {
            FunBody::Expr(root) | FunBody::Block(root) => self.expr(*root, chain),
            FunBody::None => {}
        }
    }

    /// Walk a property. Its initializer and delegate run as part of `initializer`: the owner's
    /// instance or static initialization.
    fn property(&mut self, property: &PropDecl, outer: &Chain, initializer: EnclosingDeclaration) {
        let chain = outer.named(&property.name);
        let delegated = property.delegate.is_some();
        if delegated {
            self.next(&chain);
        }
        let initializer_chain = chain.clone().inside(initializer);
        self.in_callable(|inventor| {
            inventor.annotation_arguments(&property.annotation_args, &initializer_chain);
            inventor.parameters(&property.context_params, &initializer_chain);
            for initializer in property.init.iter().chain(property.delegate.iter()) {
                inventor.expr(*initializer, &initializer_chain);
            }
        });
        if delegated {
            // The accessors pass a reference to the property itself to `getValue`/`setValue`.
            self.next(&chain);
            if property.is_var {
                self.next(&chain);
            }
        }
        if property.getter.is_some() || !property.getter_annotations.is_empty() {
            let getter_chain = chain.clone().inside(Getter(property.name.clone()));
            self.in_callable(|inventor| {
                for argument in property
                    .getter_annotations
                    .iter()
                    .flat_map(|it| &it.arguments)
                {
                    inventor.expr(*argument, &getter_chain);
                }
                if let Some(getter) = &property.getter {
                    inventor.body(getter, &getter_chain);
                }
            });
        }
        if let Some(setter) = &property.setter {
            let setter_chain = chain.clone().inside(Setter(property.name.clone()));
            self.in_callable(|inventor| {
                for argument in setter
                    .annotations
                    .iter()
                    .chain(&setter.param_annotations)
                    .flat_map(|it| &it.arguments)
                {
                    inventor.expr(*argument, &setter_chain);
                }
                if let Some(body) = &setter.body {
                    inventor.body(body, &setter_chain);
                }
            });
        }
    }

    /// Walk a classifier's members in `chain`. `anonymous` is set for an anonymous object, whose
    /// super-constructor arguments its construction site has already walked in the outer chain.
    /// Its initializers share one conversion scope; each property, function and secondary
    /// constructor has its own.
    fn class_body(
        &mut self,
        declaration: DeclId,
        class: &ClassDecl,
        chain: &Chain,
        anonymous: bool,
    ) {
        self.in_callable(|inventor| {
            inventor.class_body_in_scope(declaration, class, chain, anonymous);
        });
    }

    fn class_body_in_scope(
        &mut self,
        declaration: DeclId,
        class: &ClassDecl,
        chain: &Chain,
        anonymous: bool,
    ) {
        // The constructor contributes no name: its parameters' defaults, the superclass arguments
        // and every `init` block are numbered in the class's own chain.
        self.annotation_arguments(&class.annotation_args, chain);
        let constructor = chain.clone().inside(InstanceInitializer);
        self.annotation_arguments(&class.primary_ctor_annotation_args, &constructor);
        self.parameters(&class.context_params, &constructor);
        for parameter in &class.props {
            self.annotation_arguments(&parameter.annotation_args, &constructor);
            if let Some(default) = parameter.default {
                self.expr(default, &constructor);
            }
        }
        if !anonymous {
            for argument in &class.base_args {
                self.expr(*argument, &constructor);
            }
        }
        // The `$$delegate_N` field adds no name of its own, like every field; the constructor
        // initializes it.
        for delegation in &class.interface_delegations {
            self.expr(delegation.value, &constructor);
        }
        // An object's properties and `init` blocks are part of its static initialization, and a
        // companion's of its outer class's.
        let initializer = if class.singleton && !anonymous {
            StaticInitializer
        } else {
            MemberInitializer
        };
        for entry in &class.enum_entries {
            // An entry with a body is an instance of its own class, whose constructor passes the
            // arguments on: they are numbered in that class's chain, not the enum's.
            let has_body = !entry.methods.is_empty()
                || !entry.props.is_empty()
                || !entry.init_order.is_empty();
            let entry_chain = if has_body {
                chain.named(&entry.name)
            } else {
                chain.clone()
            };
            // The enum's static initializer constructs every entry.
            let arguments = entry_chain.clone().inside(StaticInitializer);
            self.annotation_arguments(&entry.annotation_args, &arguments);
            for argument in &entry.args {
                self.expr(*argument, &arguments);
            }
            let entry_chain = entry_chain.inside(EnumEntry(entry.name.clone()));
            if has_body {
                self.initializers(&entry.init_order, &entry.props, &entry_chain);
                for method in &entry.methods {
                    self.function(method, &entry_chain, None);
                }
            }
        }
        // `init` blocks and secondary constructors share the class's chain, in source order.
        let mut constructors = class.secondary_ctors.iter().collect::<Vec<_>>();
        constructors.sort_by_key(|constructor| constructor.span.lo);
        let mut constructors = constructors.into_iter().peekable();
        for step in &class.init_order {
            match step {
                ClassInit::Block(block) => {
                    if super::retained_syntax::is_missing_expr(*block)
                        && self
                            .resolved
                            .is_some_and(|resolved| resolved.released_syntax)
                    {
                        continue;
                    }
                    let start = self.file.expr_spans[block.0 as usize].lo;
                    while let Some(constructor) =
                        constructors.next_if(|constructor| constructor.span.lo < start)
                    {
                        self.secondary_constructor(constructor, chain);
                    }
                    self.expr(*block, &chain.clone().inside(initializer.clone()));
                }
                ClassInit::PropInit(index) => {
                    self.property(&class.body_props[*index], chain, initializer.clone())
                }
            }
        }
        for constructor in constructors {
            self.secondary_constructor(constructor, chain);
        }
        self.uninitialized_properties(
            &class.init_order,
            &class.body_props,
            chain,
            initializer.clone(),
        );
        for (index, method) in class.methods.iter().enumerate() {
            let identity = AnonymousEnclosingFunction::Member {
                class: declaration,
                method: u32::try_from(index).expect("too many class methods"),
            };
            self.function(method, chain, Some(identity));
        }
    }

    fn initializers(&mut self, order: &[ClassInit], properties: &[PropDecl], chain: &Chain) {
        for step in order {
            match step {
                ClassInit::Block(block) => {
                    self.expr(*block, &chain.clone().inside(MemberInitializer))
                }
                ClassInit::PropInit(index) => {
                    self.property(&properties[*index], chain, MemberInitializer)
                }
            }
        }
        self.uninitialized_properties(order, properties, chain, MemberInitializer);
    }

    /// An interface or computed member property initializes nothing in `order`, yet its accessor
    /// bodies still declare local classifiers and callable references.
    fn uninitialized_properties(
        &mut self,
        order: &[ClassInit],
        properties: &[PropDecl],
        chain: &Chain,
        initializer: EnclosingDeclaration,
    ) {
        for (index, property) in properties.iter().enumerate() {
            let initialized = order.iter().any(
                |step| matches!(step, ClassInit::PropInit(initialized) if *initialized == index),
            );
            if !initialized {
                self.property(property, chain, initializer.clone());
            }
        }
    }

    fn secondary_constructor(&mut self, constructor: &crate::ast::SecondaryCtor, outer: &Chain) {
        self.in_callable(|inventor| inventor.secondary_constructor_in_scope(constructor, outer));
    }

    fn secondary_constructor_in_scope(
        &mut self,
        constructor: &crate::ast::SecondaryCtor,
        outer: &Chain,
    ) {
        let chain = &outer.clone().inside(InstanceInitializer);
        self.parameters(&constructor.params, chain);
        match &constructor.delegation {
            CtorDelegation::This(call) | CtorDelegation::Super(call) => {
                for argument in &call.args {
                    self.expr(*argument, chain);
                }
            }
            CtorDelegation::None => {}
        }
        if let Some(body) = constructor.body {
            self.expr(body, chain);
        }
    }

    fn expr(&mut self, expression: ExprId, chain: &Chain) {
        if !self.visited_exprs.insert(expression) {
            return;
        }
        if super::retained_syntax::is_missing_expr(expression)
            && self
                .resolved
                .is_some_and(|resolved| resolved.released_syntax)
        {
            return;
        }
        if self
            .resolved
            .is_some_and(|resolved| resolved.contract_descriptions.contains(&expression))
        {
            return;
        }
        self.expression_depth = self
            .expression_depth
            .checked_add(1)
            .expect("expression nesting exceeds u32");
        let check_stack = self.expression_depth == 1
            || self
                .expression_depth
                .is_multiple_of(EXPRESSION_STACK_CHECK_INTERVAL);
        if check_stack {
            crate::wide_stack::on_wide_stack(|| self.expr_inner(expression, chain));
        } else {
            self.expr_inner(expression, chain);
        }
        self.expression_depth -= 1;
    }

    /// Name the conversion resolution selected for the value `expression`, if any. Like a bound
    /// reference, the conversion takes the next position of `chain` and its operand is walked
    /// inside it; the returned chain is where the operand is walked.
    fn function_value_conversion(&mut self, expression: ExprId, chain: &Chain) -> Option<Chain> {
        if !self
            .resolved
            .is_some_and(|resolved| resolved.converted.contains(&expression))
        {
            return None;
        }
        let own = self.next(chain);
        let scope = self
            .conversion_scopes
            .last_mut()
            .expect("the walk always has an enclosing callable");
        let ordinal = *scope;
        *scope += 1;
        self.names.conversions.insert(
            expression,
            FunctionValueConversionName {
                provenance: chain.provenance(Some(Self::ordinal(&own))),
                ordinal,
            },
        );
        Some(own)
    }

    /// Whether `expression` is a reference whose `name` alone is read, which is never created.
    fn reads_only_name(&self, expression: ExprId) -> bool {
        self.resolved.is_some_and(|resolved| {
            resolved
                .name_reads
                .values()
                .any(|(reference, _)| *reference == expression)
        })
    }

    fn expr_inner(&mut self, expression: ExprId, chain: &Chain) {
        let file = self.file;
        let converted = self.function_value_conversion(expression, chain);
        let chain = converted.as_ref().unwrap_or(chain);
        match file.expr(expression) {
            Expr::Lambda { body, .. } => {
                let own = self.next(chain);
                // A lambda a target compiles to a class of its own (a suspend lambda's
                // `SuspendLambda`) is named by its position in the chain. Whether it is suspend
                // is only known once it is typed, so every lambda carries the name.
                self.names
                    .references
                    .insert(expression, chain.provenance(Some(Self::ordinal(&own))));
                let lambda_chain = own.inside(Lambda);
                self.in_callable(|inventor| inventor.expr(*body, &lambda_chain));
            }
            // A class literal has no generated callable-reference class and therefore consumes no
            // position, nor does a reference whose `name` alone is read. Its bound expression, when
            // present, remains in the surrounding chain.
            Expr::CallableRef { receiver, .. }
                if file.class_literal_references.contains(&expression.0)
                    || self.reads_only_name(expression) =>
            {
                if let Some(receiver) = receiver {
                    self.expr(*receiver, chain);
                }
            }
            // A bound receiver is walked inside the reference, like the lambda body it becomes.
            Expr::CallableRef { receiver, .. } => {
                let own = self.next(chain);
                let ordinal = own
                    .segments
                    .last()
                    .and_then(|ordinal| ordinal.parse().ok())
                    .expect("a callable-reference position is an ordinal");
                self.names
                    .references
                    .insert(expression, chain.provenance(Some(ordinal)));
                if let Some(receiver) = receiver {
                    self.expr(*receiver, &own);
                }
            }
            Expr::Call { .. } if file.anonymous_object_classes.contains_key(&expression) => {
                let declaration = file.anonymous_object_classes[&expression];
                let own = self.next(chain);
                let Decl::Class(class) = file.decl(declaration) else {
                    return;
                };
                let ordinal = own
                    .segments
                    .last()
                    .and_then(|ordinal| ordinal.parse().ok())
                    .expect("an anonymous-object position is an ordinal");
                self.names
                    .classes
                    .insert(declaration, chain.provenance(Some(ordinal)));
                if let Some(function) = chain.enclosing_function {
                    self.names
                        .anonymous_enclosing_functions
                        .insert(declaration, function);
                }
                for argument in &class.base_args {
                    self.expr(*argument, chain);
                }
                let own = Chain {
                    enclosing_function: chain.enclosing_function,
                    ..Chain::classifier(Some(declaration), format!("anonymous:{}", class.span.lo))
                };
                self.class_body(declaration, class, &own, true);
            }
            _ => {
                // Children in evaluation order; a block interleaves statements with none.
                let children = std::cell::RefCell::new(Vec::new());
                file.any_child_expr(
                    expression,
                    &mut |child| {
                        children.borrow_mut().push(Child::Expr(child));
                        false
                    },
                    &mut |statement| {
                        children.borrow_mut().push(Child::Stmt(statement));
                        false
                    },
                );
                for child in children.into_inner() {
                    match child {
                        Child::Expr(child) => self.expr(child, chain),
                        Child::Stmt(statement) => self.stmt(statement, chain),
                    }
                }
            }
        }
    }

    /// The classifiers a local class declares as members. Each roots its own chain; its own name
    /// follows its owner's, which declaration stabilization records.
    fn local_member_classifier_bodies(&mut self, statement: StmtId, local_class: &Chain) {
        let file = self.file;
        let Some(members) = file.local_class_nested.get(&statement) else {
            return;
        };
        for &member in members {
            if self.local_member_classifiers.get(&member) != Some(&statement) {
                continue;
            }
            if let Decl::Class(class) = file.decl(member) {
                let own = Chain {
                    enclosing_function: local_class.enclosing_function,
                    ..Chain::classifier(Some(member), format!("local:{}", class.span.lo))
                };
                self.class_body(member, class, &own, false);
            }
        }
    }

    fn stmt(&mut self, statement: StmtId, chain: &Chain) {
        let file = self.file;
        match file.stmt(statement) {
            Stmt::Local { name, init, .. } => self.expr(*init, &chain.named(name)),
            Stmt::LocalDelegate {
                name,
                is_var,
                delegate,
                ..
            } => {
                let property = chain.named(name);
                self.next(&property);
                self.expr(*delegate, &property);
                // Its accessors are local functions without a source name.
                self.next(&property);
                if *is_var {
                    self.next(&property);
                }
            }
            Stmt::LocalFun(function) => self.function(function, chain, None),
            Stmt::LocalClass(source) => {
                if let Some(&declaration) = file.local_class_decls.get(&statement) {
                    if let Decl::Class(hoisted) = file.decl(declaration) {
                        self.names
                            .classes
                            .insert(declaration, chain.named(&source.name).provenance(None));
                        let own = Chain {
                            enclosing_function: chain.enclosing_function,
                            ..Chain::classifier(
                                Some(declaration),
                                format!("local:{}", source.name_span.lo),
                            )
                        };
                        self.class_body(declaration, hoisted, &own, false);
                        self.local_member_classifier_bodies(statement, &own);
                    }
                }
            }
            _ => {
                let mut children = Vec::new();
                file.any_child_stmt(statement, &mut |child| {
                    children.push(child);
                    false
                });
                for child in children {
                    self.expr(child, chain);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::LangFeatures;
    use crate::frontend::parse_source;

    #[test]
    fn anonymous_object_counter_keys_do_not_collide_across_unit_parses() {
        let first_unit = "fun first(): Any = object { fun nested(): Any = object {} }";
        let second_unit =
            "                                                             fun second(): Any = object { fun nested(): Any = object {} }";
        let combined = format!("{first_unit}\n{second_unit}");

        let parse = |source| {
            let mut diags = crate::diag::DiagSink::new();
            let file = parse_source(source, &LangFeatures::new(), &mut diags);
            assert!(!diags.has_errors(), "{:#?}", diags.diags);
            file
        };

        let unit_a = parse(first_unit);
        let unit_b = parse(second_unit);
        let full = parse(&combined);

        let mut shared_counters = HashMap::default();
        let invented_a = invent(&unit_a, &mut shared_counters);
        let invented_b = invent(&unit_b, &mut shared_counters);

        let mut full_counters = HashMap::default();
        let invented_full = invent(&full, &mut full_counters);

        let nested_ordinals = |file: &File, invented: &InventedLocalNames| {
            let mut entries = file
                .anonymous_object_classes
                .iter()
                .map(|(expr, decl)| {
                    (
                        file.expr_spans[expr.0 as usize].lo,
                        invented.classes[decl].segments.clone(),
                        invented.classes[decl].ordinal,
                    )
                })
                .collect::<Vec<_>>();
            entries.sort_unstable_by_key(|(lo, _, _)| *lo);
            entries
                .into_iter()
                .filter(|(_, segments, _)| segments.as_slice() == ["nested"])
                .map(|(_, _, ordinal)| ordinal)
                .collect::<Vec<_>>()
        };

        assert_eq!(nested_ordinals(&unit_a, &invented_a), vec![Some(1)]);
        assert_eq!(nested_ordinals(&unit_b, &invented_b), vec![Some(1)]);
        assert_eq!(
            nested_ordinals(&full, &invented_full),
            vec![Some(1), Some(1)]
        );
    }
}
