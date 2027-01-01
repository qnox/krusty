//! Calls through an interface, `is` against one, and the interface tables both read: what only the
//! whole program decides, written when the module is finished, as the link does on Native
//! (`krusty::native::interface_calls`).
//!
//! An interface member is numbered by the module that declares its interface
//! (`krusty::backend::class_tables::module_interfaces`), so it is identified here by that module and
//! its number; a dependent module reaches it by the identity the declaring module published for it
//! (`krusty::backend::interface_identity`). A call through a member is `call $stub`, one function
//! per member that no file defines. Every class with instances records, for each member it
//! implements, the function standing there, and every interface it is an instance of. When the
//! module is finished each stub is written from those records: a direct call when one function
//! implements the member in the whole program, one `ref.test` and two direct calls when one struct
//! type separates the classes of the two functions that do, and otherwise a lookup in the
//! receiver's interface table. The members looked up are packed so that no class's table holds two
//! at one index; a class's table is an immutable `(array funcref)` its dispatch table points to,
//! null when it holds none. An `is` function per interface tests every implementing struct.
//!
//! A library classifier's member is dispatched the same way, through a member named by its KLIB
//! identity ([`InterfaceDispatch::library`]): an interface's, which the program's classes implement
//! like any other, and a class's that builtin classes override (`super::builtin_members`). A value
//! the runtime carries in a representation of its own, a string, has no interface table: a member
//! it implements records the representation's struct, and its stub tests for it first, as the
//! `is` function of an interface it is an instance of does (`super::builtin_instances`).

use krusty::fx_hash::HashMap;
use krusty::types::TypeName;

use super::encode::{BlockType, Code, Function, HeapType, Module, ValType};
use super::objects::{ObjectRoot, ITABLE_FIELD, REFERENCE};
use super::runtime::OR32;

/// One interface member of the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct MemberRef(u32);

/// One class with instances of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ClassRef(u32);

#[derive(Clone, Copy, PartialEq, Eq)]
enum InstanceTest {
    Classifier(TypeName),
    FunctionInvoke(usize),
    SuspendFunction(usize),
}

/// The program's interface members, their implementations and the interfaces' instances.
#[derive(Default)]
pub(super) struct InterfaceDispatch {
    members: Vec<Member>,
    /// Each member by the module that numbered it and its number there.
    numbered: HashMap<(String, u32), MemberRef>,
    /// Each member a source module published an identity for, by that identity.
    identities: HashMap<Vec<u8>, (MemberRef, TypeName)>,
    /// Each member of a library classifier something names, by its KLIB identity.
    library: HashMap<Vec<u8>, (MemberRef, TypeName)>,
    /// Runtime callable protocols, interned by their checked physical arity.
    function_invokes: HashMap<usize, MemberRef>,
    classes: Vec<ClassRecord>,
    /// The `is` function of each interface something tests, in the order they were asked for.
    tests: Vec<(InstanceTest, u32)>,
    /// Each runtime representation with no interface table, by its struct, and the interfaces
    /// its values are instances of.
    representations: Vec<(u32, Vec<TypeName>)>,
    /// The function that throws the Kotlin `NullPointerException`, which every stub calls on a
    /// `null` receiver once a call site has recorded it; until then a `null` receiver traps.
    null_receiver: Option<u32>,
}

struct Member {
    params: Vec<ValType>,
    results: Vec<ValType>,
    ty: u32,
    /// Declared once a call goes through the member.
    stub: Option<u32>,
    implementations: Vec<(ClassRef, u32)>,
    /// The implementations of runtime representations with no interface table, by their struct,
    /// tested for in this order before the classes' implementations are reached.
    representations: Vec<(u32, u32)>,
    /// Why a class implementing this library member has no implementation this generator can
    /// write: a call through the member declines with it.
    unimplementable: Option<String>,
    /// Declaring nominal classifiers of its exact identities, including published aliases.
    /// Every instance of each classifier must implement this member.
    declaring_owners: Vec<TypeName>,
    /// The body the library interface declares for this member, which implements it for every
    /// instance of the interface whose class does not override it.
    default: Option<u32>,
    protocol_arity: Option<usize>,
}

struct ClassRecord {
    /// The class's struct, then each struct it is declared a subtype of, nearest first.
    ancestors: Vec<u32>,
    /// The global its dispatch table reads its interface table from.
    itable: u32,
    interfaces: Vec<TypeName>,
    function_arities: Vec<usize>,
    suspend_arities: Vec<usize>,
}

/// How a stub reaches the implementations of its member.
enum Shape {
    /// Nothing implements it, so nothing reaches it.
    Unreachable,
    Direct(u32),
    /// `then` for an instance of `structure`, `otherwise` for every other implementation.
    Tested {
        structure: u32,
        then: u32,
        otherwise: u32,
    },
    /// Through the receiver's interface table, at this index.
    Table(u32),
}

impl InterfaceDispatch {
    /// The member numbered `number` by `module_name`, carried as `params` (the receiver first) and
    /// `results`. Every file naming the member must carry it alike.
    pub(super) fn numbered(
        &mut self,
        module: &mut Module,
        module_name: &str,
        number: u32,
        (params, results): (Vec<ValType>, Vec<ValType>),
    ) -> Result<MemberRef, String> {
        if let Some(&member) = self.numbered.get(&(module_name.to_owned(), number)) {
            let known = &self.members[member.0 as usize];
            if known.params != params || known.results != results {
                return Err("an interface member carried two ways".to_string());
            }
            return Ok(member);
        }
        let member = self.unnumbered(module, (params, results));
        self.numbered
            .insert((module_name.to_owned(), number), member);
        Ok(member)
    }

    /// The member numbered `number` by `module_name` that `identity` names. A file that calls
    /// the member through the library's view before its module publishes it met the same
    /// declaration: the number joins the member that view made, as the view joins a published one.
    pub(super) fn numbered_as(
        &mut self,
        module: &mut Module,
        module_name: &str,
        number: u32,
        identity: &[u8],
        signature: (Vec<ValType>, Vec<ValType>),
    ) -> Result<MemberRef, String> {
        let key = (module_name.to_owned(), number);
        if !self.numbered.contains_key(&key) {
            if let Some(&(member, _)) = self.library.get(identity) {
                let known = &self.members[member.0 as usize];
                if known.params != signature.0 || known.results != signature.1 {
                    return Err("an interface member carried two ways".to_string());
                }
                self.numbered.insert(key, member);
                return Ok(member);
            }
        }
        self.numbered(module, module_name, number, signature)
    }

    /// A member no interface numbers, carried as `params` (the receiver first) and `results`.
    fn unnumbered(
        &mut self,
        module: &mut Module,
        (params, results): (Vec<ValType>, Vec<ValType>),
    ) -> MemberRef {
        let member = MemberRef(self.members.len() as u32);
        let ty = module.func_type(params.clone(), results.clone());
        self.members.push(Member {
            params,
            results,
            ty,
            stub: None,
            implementations: Vec::new(),
            representations: Vec::new(),
            unimplementable: None,
            declaring_owners: Vec::new(),
            default: None,
            protocol_arity: None,
        });
        member
    }

    /// The common physical callable protocol. Its arguments and result are erased references;
    /// declaration identities remain separate and are never synthesized from this arity.
    pub(super) fn function_invoke(&mut self, module: &mut Module, arity: usize) -> MemberRef {
        if let Some(&member) = self.function_invokes.get(&arity) {
            return member;
        }
        let member = self.unnumbered(module, (vec![REFERENCE; arity + 1], vec![REFERENCE]));
        self.members[member.0 as usize].protocol_arity = Some(arity);
        self.function_invokes.insert(arity, member);
        member
    }

    /// Membership is authenticated independently of whether an invocation can be emitted.
    pub(super) fn function_instance_of(&mut self, class: ClassRef, arity: usize, suspend: bool) {
        let arities = &mut self.classes[class.0 as usize].function_arities;
        if !arities.contains(&arity) {
            arities.push(arity);
        }
        if suspend {
            let arities = &mut self.classes[class.0 as usize].suspend_arities;
            if !arities.contains(&arity) {
                arities.push(arity);
            }
        }
    }

    pub(super) fn suspend_function_test(&mut self, module: &mut Module, arity: usize) -> u32 {
        self.instance_test(module, InstanceTest::SuspendFunction(arity))
    }

    pub(super) fn function_test(&mut self, module: &mut Module, arity: usize) -> u32 {
        self.instance_test(module, InstanceTest::FunctionInvoke(arity))
    }

    /// The member `owner` declares whose KLIB identity is `identity`
    /// (`krusty::backend::interface_identity`), carried as `params` (the receiver first) and
    /// `results`. A call through it and every class implementing it name it alike, whichever
    /// comes first.
    pub(super) fn library(
        &mut self,
        module: &mut Module,
        owner: TypeName,
        identity: &[u8],
        (params, results): (Vec<ValType>, Vec<ValType>),
    ) -> Result<MemberRef, String> {
        // The same exact declaration must retain its owner and prototype when its numbered
        // source publication and a dependency view meet. Aliased declarations may share a member,
        // but every declaring interface contributes its instance-completeness obligation.
        let known = self
            .identities
            .get(identity)
            .or_else(|| self.library.get(identity))
            .copied();
        let member = if let Some((member, declared_owner)) = known {
            if declared_owner != owner {
                return Err("one interface identity has two declaring owners".into());
            }
            let known = &self.members[member.0 as usize];
            if known.params != params || known.results != results {
                return Err("a library member carried two ways".into());
            }
            member
        } else {
            self.unnumbered(module, (params, results))
        };
        let owners = &mut self.members[member.0 as usize].declaring_owners;
        if !owners.contains(&owner) {
            owners.push(owner);
        }
        self.library.insert(identity.to_vec(), (member, owner));
        Ok(member)
    }

    /// Publish the checked declaring owner beside the exact exported identity. This does not
    /// mark a call or manufacture an implementation; it authenticates a later dependency join.
    pub(super) fn publish(
        &mut self,
        identity: Vec<u8>,
        owner: TypeName,
        member: MemberRef,
    ) -> Result<(), String> {
        if self
            .identities
            .get(&identity)
            .or_else(|| self.library.get(&identity))
            .is_some_and(|known| *known != (member, owner))
        {
            return Err("two interface declarations published one identity".into());
        }
        let owners = &mut self.members[member.0 as usize].declaring_owners;
        if !owners.contains(&owner) {
            owners.push(owner);
        }
        self.identities.insert(identity, (member, owner));
        Ok(())
    }

    /// The member a source module published `identity` for; `None` for a member of a library
    /// interface, which no stub calls.
    pub(super) fn identified(&self, identity: &[u8]) -> Option<MemberRef> {
        self.identities.get(identity).map(|(member, _)| *member)
    }

    /// The function type `member` is carried as.
    pub(super) fn ty(&self, member: MemberRef) -> u32 {
        self.members[member.0 as usize].ty
    }

    /// Record the function a stub calls on a `null` receiver.
    pub(super) fn throw_on_null_receiver(&mut self, thrower: u32) {
        self.null_receiver.get_or_insert(thrower);
    }

    /// Whether a stub's `null` receiver already throws.
    pub(super) fn throws_on_null_receiver(&self) -> bool {
        self.null_receiver.is_some()
    }

    /// The stub a call through `member` goes to.
    pub(super) fn stub(&mut self, module: &mut Module, member: MemberRef) -> u32 {
        *self.members[member.0 as usize]
            .stub
            .get_or_insert_with(|| module.declare())
    }

    /// Record a class with instances whose struct is `ancestors[0]`, declared a subtype of the
    /// rest; the global its dispatch table reads its interface table from comes with it.
    pub(super) fn class(
        &mut self,
        module: &mut Module,
        itable_type: u32,
        ancestors: Vec<u32>,
    ) -> (ClassRef, u32) {
        let mut init = Code::default();
        init.ref_null(HeapType::Concrete(itable_type));
        let itable = module.constant_global(ValType::nullable(itable_type), init);
        let class = ClassRef(self.classes.len() as u32);
        self.classes.push(ClassRecord {
            ancestors,
            itable,
            interfaces: Vec::new(),
            function_arities: Vec::new(),
            suspend_arities: Vec::new(),
        });
        (class, itable)
    }

    /// Whether `class` already records an implementation of `member`.
    pub(super) fn implements(&self, class: ClassRef, member: MemberRef) -> bool {
        self.members[member.0 as usize]
            .implementations
            .iter()
            .any(|(known, _)| *known == class)
    }

    /// Record that `function`, carried as `member` is, implements `member` for `class`.
    pub(super) fn implement(
        &mut self,
        class: ClassRef,
        member: MemberRef,
        function: u32,
    ) -> Result<(), String> {
        let implementations = &mut self.members[member.0 as usize].implementations;
        match implementations.iter().find(|(known, _)| *known == class) {
            Some((_, known)) if *known != function => {
                Err("a class implementing one interface member twice".to_string())
            }
            Some(_) => Ok(()),
            None => {
                implementations.push((class, function));
                Ok(())
            }
        }
    }

    /// Record that `function`, carried as `member` is, implements `member` for every value of the
    /// runtime representation `structure`, which has no interface table.
    pub(super) fn implement_representation(
        &mut self,
        member: MemberRef,
        structure: u32,
        function: u32,
    ) -> Result<(), String> {
        let representations = &mut self.members[member.0 as usize].representations;
        match representations
            .iter()
            .find(|(known, _)| *known == structure)
        {
            Some((_, known)) if *known != function => {
                Err("a representation implementing one member twice".to_string())
            }
            Some(_) => Ok(()),
            None => {
                representations.push((structure, function));
                Ok(())
            }
        }
    }

    /// Record that `function`, the body the library interface declares for `member`, implements
    /// it for every instance of the interface whose class does not override it.
    pub(super) fn interface_default(
        &mut self,
        member: MemberRef,
        function: u32,
    ) -> Result<(), String> {
        match self.members[member.0 as usize].default.replace(function) {
            Some(known) if known != function => {
                Err("an interface member with two default bodies".to_string())
            }
            _ => Ok(()),
        }
    }

    /// The classes advertising `member`'s library interface that implement it with nothing of
    /// their own.
    fn unimplemented_classes<'m>(
        &'m self,
        member: &'m Member,
    ) -> impl Iterator<Item = ClassRef> + 'm {
        self.classes
            .iter()
            .enumerate()
            .filter(move |(class, record)| {
                let advertised = member
                    .protocol_arity
                    .is_some_and(|arity| record.function_arities.contains(&arity))
                    || member
                        .declaring_owners
                        .iter()
                        .any(|owner| record.interfaces.contains(owner));
                advertised
                    && !member
                        .implementations
                        .iter()
                        .any(|(known, _)| known.0 as usize == *class)
            })
            .map(|(class, _)| ClassRef(class as u32))
    }

    /// Record that a class implements the library member `member` with something this generator
    /// cannot write, which declines the program only if a call goes through the member.
    pub(super) fn unimplementable(&mut self, member: MemberRef, reason: String) {
        self.members[member.0 as usize]
            .unimplementable
            .get_or_insert(reason);
    }

    /// Why the program cannot be dispatched: a member a call goes through that a class implements
    /// with something this generator cannot write, or a library member some instance of its
    /// classifier implements with nothing, such as an object the runtime creates.
    pub(super) fn declined(&self) -> Option<String> {
        let called = self.members.iter().filter(|member| member.stub.is_some());
        for member in called {
            if let Some(reason) = &member.unimplementable {
                return Some(reason.clone());
            }
            if member.default.is_some() {
                continue;
            }
            if let Some(arity) = member.protocol_arity {
                let unimplemented = self.classes.iter().enumerate().any(|(class, record)| {
                    record.function_arities.contains(&arity)
                        && !member
                            .implementations
                            .iter()
                            .any(|(known, _)| known.0 as usize == class)
                });
                if unimplemented {
                    return Some(format!(
                        "a callable of arity {arity} with no emitted invocation"
                    ));
                }
            }
            for owner in &member.declaring_owners {
                let unimplemented = self.classes.iter().enumerate().any(|(class, record)| {
                    record.interfaces.contains(owner)
                        && !member
                            .implementations
                            .iter()
                            .any(|(known, _)| known.0 as usize == class)
                });
                if unimplemented {
                    return Some(format!(
                        "a call of a `{}` member on an instance that does not implement it",
                        owner.render()
                    ));
                }
            }
        }
        None
    }

    /// Record that `class`'s instances are instances of `interface`.
    pub(super) fn instance_of(&mut self, class: ClassRef, interface: TypeName) {
        let interfaces = &mut self.classes[class.0 as usize].interfaces;
        if !interfaces.contains(&interface) {
            interfaces.push(interface);
        }
    }

    /// Record that every value of the runtime representation `structure`, which has no interface
    /// table, is an instance of `interface`.
    pub(super) fn representation_instance_of(&mut self, structure: u32, interface: TypeName) {
        let index = match self
            .representations
            .iter()
            .position(|(known, _)| *known == structure)
        {
            Some(index) => index,
            None => {
                self.representations.push((structure, Vec::new()));
                self.representations.len() - 1
            }
        };
        let interfaces = &mut self.representations[index].1;
        if !interfaces.contains(&interface) {
            interfaces.push(interface);
        }
    }

    /// `(ref null eq) -> i32`: whether a value is an instance of `interface`.
    pub(super) fn test(&mut self, module: &mut Module, interface: TypeName) -> u32 {
        self.instance_test(module, InstanceTest::Classifier(interface))
    }

    fn instance_test(&mut self, module: &mut Module, interface: InstanceTest) -> u32 {
        if let Some((_, function)) = self.tests.iter().find(|(known, _)| *known == interface) {
            return *function;
        }
        let function = module.declare();
        self.tests.push((interface, function));
        function
    }

    /// Write every stub, interface table and `is` function from what the program recorded.
    pub(super) fn finalize(mut self, module: &mut Module, objects: &ObjectRoot) {
        // An interface default implements its member for every class that does not override it.
        for index in 0..self.members.len() {
            let member = &self.members[index];
            let Some(default) = member.default.filter(|_| member.stub.is_some()) else {
                continue;
            };
            let inheriting = self.unimplemented_classes(member).collect::<Vec<_>>();
            self.members[index]
                .implementations
                .extend(inheriting.into_iter().map(|class| (class, default)));
        }
        let mut tables: Vec<Vec<Option<u32>>> = vec![Vec::new(); self.classes.len()];
        let mut stubs = Vec::new();
        for member in &self.members {
            let Some(stub) = member.stub else {
                continue;
            };
            let shape = self.shape(member).unwrap_or_else(|| {
                let index = (0..)
                    .find(|index| {
                        member.implementations.iter().all(|(class, _)| {
                            tables[class.0 as usize]
                                .get(*index as usize)
                                .is_none_or(Option::is_none)
                        })
                    })
                    .expect("some index is free in every table");
                for (class, function) in &member.implementations {
                    let table = &mut tables[class.0 as usize];
                    if table.len() <= index as usize {
                        table.resize(index as usize + 1, None);
                    }
                    table[index as usize] = Some(*function);
                }
                Shape::Table(index)
            });
            stubs.push((stub, member, shape));
        }
        for (stub, member, shape) in stubs {
            let code = stub_body(member, &shape, objects, self.null_receiver);
            module.define(
                stub,
                Function {
                    ty: member.ty,
                    locals: Vec::new(),
                    code,
                },
            );
        }
        for (class, entries) in self.classes.iter().zip(tables) {
            if entries.is_empty() {
                continue;
            }
            let mut init = Code::default();
            for entry in &entries {
                match entry {
                    Some(function) => {
                        module.reference_function(*function);
                        init.ref_func(*function);
                    }
                    None => {
                        init.ref_null(HeapType::Func);
                    }
                }
            }
            init.array_new_fixed(objects.itable, entries.len() as u32);
            module.set_constant_init(class.itable, init);
        }
        let ty = module.func_type(vec![REFERENCE], vec![ValType::I32]);
        for (interface, function) in &self.tests {
            let code = self.test_body(*interface);
            module.define(
                *function,
                Function {
                    ty,
                    locals: Vec::new(),
                    code,
                },
            );
        }
    }

    /// The stub shape that needs no interface table, if `member` has one.
    fn shape(&self, member: &Member) -> Option<Shape> {
        let mut functions = member
            .implementations
            .iter()
            .map(|(_, function)| *function)
            .collect::<Vec<_>>();
        functions.sort_unstable();
        functions.dedup();
        match functions[..] {
            [] => Some(Shape::Unreachable),
            [only] => Some(Shape::Direct(only)),
            [first, second] => {
                [(first, second), (second, first)]
                    .into_iter()
                    .find_map(|(then, otherwise)| {
                        let classes = |function: u32| {
                            member
                                .implementations
                                .iter()
                                .filter(move |(_, known)| *known == function)
                                .map(|(class, _)| &self.classes[class.0 as usize])
                        };
                        let seed = classes(then).next()?;
                        let structure = seed.ancestors.iter().copied().find(|structure| {
                            classes(then).all(|class| class.ancestors.contains(structure))
                                && classes(otherwise)
                                    .all(|class| !class.ancestors.contains(structure))
                        })?;
                        Some(Shape::Tested {
                            structure,
                            then,
                            otherwise,
                        })
                    })
            }
            _ => None,
        }
    }

    /// `ref.test` of every representation and struct implementing `interface`, but a subtype of
    /// a struct already tested.
    fn test_body(&self, interface: InstanceTest) -> Code {
        let implementors = self
            .classes
            .iter()
            .filter(|class| match interface {
                InstanceTest::Classifier(classifier) => class.interfaces.contains(&classifier),
                InstanceTest::FunctionInvoke(arity) => class.function_arities.contains(&arity),
                InstanceTest::SuspendFunction(arity) => class.suspend_arities.contains(&arity),
            })
            .collect::<Vec<_>>();
        let mut code = Code::default();
        code.i32_const(0);
        for (structure, interfaces) in &self.representations {
            if matches!(interface, InstanceTest::Classifier(classifier) if interfaces.contains(&classifier))
            {
                code.local_get(0)
                    .ref_test(false, HeapType::Concrete(*structure))
                    .op(OR32);
            }
        }
        let mut tested = Vec::new();
        for class in &implementors {
            let structure = class.ancestors[0];
            let covered = implementors
                .iter()
                .any(|other| class.ancestors[1..].contains(&other.ancestors[0]));
            if covered || tested.contains(&structure) {
                continue;
            }
            tested.push(structure);
            code.local_get(0)
                .ref_test(false, HeapType::Concrete(structure))
                .op(OR32);
        }
        code
    }
}

/// Push every parameter of a stub carried as `member` is.
fn forward(code: &mut Code, member: &Member) {
    for local in 0..member.params.len() as u32 {
        code.local_get(local);
    }
}

fn stub_body(
    member: &Member,
    shape: &Shape,
    objects: &ObjectRoot,
    null_receiver: Option<u32>,
) -> Code {
    let mut code = Code::default();
    // A call on `null` throws the Kotlin NPE, as an invocation on the JVM does, once every
    // argument has been evaluated.
    if let Some(thrower) = null_receiver {
        code.local_get(0).ref_is_null().if_(BlockType::Empty);
        code.call(thrower).end();
    }
    if member.protocol_arity.is_some() {
        // Invocation evaluates every argument before checking the receiver, including when one
        // implementation lets the dispatch use a direct call and never reads its receiver.
        code.local_get(0).ref_as_non_null().drop_();
    }
    // A representation with no interface table answers before the table is read.
    for &(structure, function) in &member.representations {
        code.local_get(0)
            .ref_test(false, HeapType::Concrete(structure))
            .if_(BlockType::Empty);
        forward(&mut code, member);
        code.call(function).return_().end();
    }
    match *shape {
        Shape::Unreachable => {
            code.unreachable();
        }
        Shape::Direct(function) => {
            forward(&mut code, member);
            code.call(function);
        }
        Shape::Tested {
            structure,
            then,
            otherwise,
        } => {
            let result = match member.results[..] {
                [] => BlockType::Empty,
                [value] => BlockType::Value(value),
                _ => unreachable!("a Kotlin member answers one value at most"),
            };
            code.local_get(0)
                .ref_test(false, HeapType::Concrete(structure))
                .if_(result);
            forward(&mut code, member);
            code.call(then).else_();
            forward(&mut code, member);
            code.call(otherwise).end();
        }
        Shape::Table(index) => {
            forward(&mut code, member);
            code.local_get(0)
                .ref_cast(false, HeapType::Concrete(objects.object))
                .struct_get(objects.object, 0)
                .struct_get(objects.any_table, ITABLE_FIELD)
                .i32_const(index as i32)
                .array_get(objects.itable)
                .ref_cast(false, HeapType::Concrete(member.ty))
                .call_ref(member.ty);
        }
    }
    code
}

#[cfg(test)]
mod tests;
