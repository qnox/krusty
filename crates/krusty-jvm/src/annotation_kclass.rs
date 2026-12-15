//! JVM storage of a Kotlin annotation member whose semantic type is `KClass`.
//!
//! An annotation interface method returns `java.lang.Class`, and the synthetic implementation
//! stores that class. The constructor still receives the `KClass` the call site built, converts it
//! with `JvmClassMappingKt.getJavaClass`, and `equals` rebuilds a `KClass` before comparing.
//! `hashCode` hashes the stored `Class` through `Object.hashCode`: `Class` declares none of its
//! own, and `Int::class` / `Integer::class` are equal as `KClass` values while their stored
//! classes (`int` and `java.lang.Integer`) hash differently.

use krusty::backend::BackendClassifierSource;
use krusty::ir::IrFile;
use krusty::jvm::classfile::{ClassWriter, CodeBuilder};
use krusty::types::{type_name, Ty, TypeName};

fn kclass_classifier() -> TypeName {
    type_name("kotlin/reflect/KClass")
}

fn java_class_classifier() -> TypeName {
    type_name("java/lang/Class")
}

/// The non-null classifier is `kotlin.reflect.KClass`, whatever type argument it carries.
pub(crate) fn is_annotation_kclass(ty: Ty) -> bool {
    ty.non_null().obj_internal() == Some(kclass_classifier())
}

/// `Array<KClass<…>>`. Nested arrays are not annotation `KClass` arrays: kotlinc maps only the
/// outer array of `KClass`.
pub(crate) fn is_annotation_kclass_array(ty: Ty) -> bool {
    let ty = ty.non_null();
    ty.is_reference_array() && ty.array_elem().is_some_and(is_annotation_kclass)
}

/// The JVM type an annotation member of `ty` is stored and returned as.
pub(crate) fn annotation_member_jvm_type(ty: Ty) -> Ty {
    if is_annotation_kclass(ty) {
        Ty::obj("java/lang/Class")
    } else if is_annotation_kclass_array(ty) {
        Ty::array(Ty::obj("java/lang/Class"))
    } else {
        ty
    }
}

/// JVM result of a property read planned without the declaring class file. Annotation members
/// declared `KClass` use `java.lang.Class`; every other property keeps its semantic type.
pub(crate) fn annotation_member_read_type(
    classifiers: &dyn BackendClassifierSource,
    owner: TypeName,
    ty: Ty,
) -> Ty {
    if classifiers
        .classifier(owner)
        .is_some_and(|classifier| classifier.is_annotation())
    {
        annotation_member_jvm_type(ty)
    } else {
        ty
    }
}

/// The single type argument of a `KClass` member. A raw or star `KClass` is `*`.
pub(crate) enum KClassArgument {
    Star,
    Projected(Ty),
}

pub(crate) fn kclass_argument(ty: Ty) -> Option<KClassArgument> {
    if !is_annotation_kclass(ty) {
        return None;
    }
    match ty.non_null().type_args().first().copied() {
        None => Some(KClassArgument::Star),
        Some(argument) if argument.is_star_projection() => Some(KClassArgument::Star),
        Some(argument) => Some(KClassArgument::Projected(argument)),
    }
}

/// `KClass.java` — the value on the stack is a `KClass`, the result is its `java.lang.Class`.
pub(crate) fn emit_kclass_to_class(cw: &mut ClassWriter, code: &mut CodeBuilder) {
    let method = cw.methodref(
        "kotlin/jvm/JvmClassMappingKt",
        "getJavaClass",
        "(Lkotlin/reflect/KClass;)Ljava/lang/Class;",
    );
    code.invokestatic(method, 1, 1);
}

fn is_java_class(ty: Ty) -> bool {
    ty.non_null().obj_internal() == Some(java_class_classifier())
}

fn is_java_class_array(ty: Ty) -> bool {
    let ty = ty.non_null();
    ty.is_reference_array() && ty.array_elem().is_some_and(is_java_class)
}

/// Whether reading `physical` as `logical` crosses annotation `KClass` storage, which
/// [`adapt_read_kclass`] rebuilds rather than casts.
pub(crate) fn is_kclass_storage_read(logical: Ty, physical: Ty) -> bool {
    (is_annotation_kclass(logical) && is_java_class(physical))
        || (is_annotation_kclass_array(logical) && is_java_class_array(physical))
}

/// An annotation getter left `physical` on the stack. When that value is the stored
/// `java.lang.Class` of a `KClass` member, rebuild the `KClass` and return the type now on the
/// stack. Any other pair is left untouched: a property whose Kotlin type is already `Class`, or
/// whose getter returns `KClass`, is not an annotation-storage boundary.
pub(crate) fn adapt_read_kclass(
    cw: &mut ClassWriter,
    code: &mut CodeBuilder,
    logical: Ty,
    physical: Ty,
) -> Ty {
    if is_annotation_kclass(logical) && is_java_class(physical) {
        emit_class_to_kclass(cw, code);
        Ty::obj("kotlin/reflect/KClass")
    } else if is_annotation_kclass_array(logical) && is_java_class_array(physical) {
        emit_classes_to_kclasses(cw, code);
        Ty::array(Ty::obj("kotlin/reflect/KClass"))
    } else {
        physical
    }
}

/// Rebuild the `KClass` an annotation getter's `java.lang.Class` stands for.
pub(crate) fn emit_class_to_kclass(cw: &mut ClassWriter, code: &mut CodeBuilder) {
    let method = cw.methodref(
        "kotlin/jvm/internal/Reflection",
        "getOrCreateKotlinClass",
        "(Ljava/lang/Class;)Lkotlin/reflect/KClass;",
    );
    code.invokestatic(method, 1, 1);
}

/// Rebuild `KClass`s from a `java.lang.Class` array an annotation getter returned.
pub(crate) fn emit_classes_to_kclasses(cw: &mut ClassWriter, code: &mut CodeBuilder) {
    let method = cw.methodref(
        "kotlin/jvm/internal/Reflection",
        "getOrCreateKotlinClasses",
        "([Ljava/lang/Class;)[Lkotlin/reflect/KClass;",
    );
    code.invokestatic(method, 1, 1);
}

/// Temporary local slots used to convert an `Array<KClass<*>>` constructor parameter into its
/// stored `Class<?>[]`, matching kotlinc's `Array(size) { it -> source[it].java }` loop with the
/// pending `this` receiver spilled across the loop header.
#[derive(Clone, Copy)]
pub(crate) struct KClassArrayLoopLocals {
    pub index: u16,
    pub size: u16,
    pub result: u16,
    pub item: u16,
    pub receiver_spill: u16,
}

impl KClassArrayLoopLocals {
    /// Allocate the 5 loop locals consecutively starting at `base`.
    pub(crate) fn from_base(base: u16) -> Self {
        Self {
            index: base,
            size: base + 1,
            result: base + 2,
            item: base + 3,
            receiver_spill: base + 4,
        }
    }

    /// One past the highest local slot used by this loop.
    pub(crate) fn end(self) -> u16 {
        self.receiver_spill + 1
    }
}

/// Convert `KClass[]` at `source` into a fresh `Class[]`, consuming the pending `receiver` on the
/// stack on entry (`[receiver]`) and leaving `[receiver, result]` on exit.
pub(crate) fn emit_kclass_array_to_class_array(
    cw: &mut ClassWriter,
    code: &mut CodeBuilder,
    source: u16,
    locals: KClassArrayLoopLocals,
) {
    code.push_int(0, cw);
    code.istore(locals.index);
    code.aload(source);
    code.arraylength();
    code.istore(locals.size);
    code.iload(locals.size);
    let class_type = cw.class_ref("java/lang/Class");
    code.anewarray(class_type);
    code.astore(locals.result);
    code.astore(locals.receiver_spill);
    let head = code.new_label();
    let done = code.new_label();
    code.bind(head);
    code.iload(locals.index);
    code.iload(locals.size);
    code.if_icmpge(done);
    code.iload(locals.index);
    code.istore(locals.item);
    code.aload(locals.result);
    code.iload(locals.item);
    code.aload(source);
    code.iload(locals.item);
    code.array_load(0x32, 1);
    emit_kclass_to_class(cw, code);
    code.array_store(0x53, 1);
    code.iload(locals.index);
    code.push_int(1, cw);
    code.iadd();
    code.istore(locals.index);
    code.goto(head);
    code.bind(done);
    code.aload(locals.receiver_spill);
    code.aload(locals.result);
}

/// Owner of `invokevirtual hashCode` for an annotation member's stored type.
///
/// The declared class owns the call (`String.hashCode`, `E.hashCode`) except when that class is
/// an interface — `invokevirtual` on an interface is illegal — or is `java.lang.Class`, which
/// declares no `hashCode` of its own. Both use `Object.hashCode`.
pub(crate) fn annotation_hash_owner(
    ir: &IrFile,
    symbols: &dyn BackendClassifierSource,
    ty: Ty,
) -> String {
    let Some(internal) = ty.obj_internal() else {
        return "java/lang/Object".to_string();
    };
    if internal == java_class_classifier() {
        return "java/lang/Object".to_string();
    }
    let interface = ir
        .classes
        .iter()
        .any(|class| class.fq_name == internal && (class.is_interface || class.is_annotation))
        || symbols
            .classifier(internal)
            .is_some_and(|classifier| classifier.is_interface());
    if interface {
        "java/lang/Object".to_string()
    } else {
        krusty::jvm::names::classfile_internal_name_of(internal).to_string()
    }
}
