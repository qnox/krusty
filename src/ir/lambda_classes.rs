//! A lambda a target realizes as a class of its own, and the facts its erased `invoke` bridge is
//! written from.
//!
//! A backend that builds closures at run time (the JVM's `LambdaMetafactory`) still compiles some
//! lambdas to a class: one whose signature the runtime factory cannot adapt. The lambda's function
//! becomes the class's `invoke` and its captured values the class's fields. The record below is a
//! target realization record, filled by the pass that makes the class and completed by the
//! representation passes that erase `invoke`; emission executes it.

use super::*;

/// A lambda realized as a class implementing its function type. `invoke` is the lambda's own
/// function, now an instance method of the class over the lambda's parameters. The class's fields
/// are the captured values, in capture order; `captures` keeps what each one was in source, and a
/// target spells the field and constructor parameter from it.
#[derive(Clone, Debug)]
pub struct IrLambdaClass {
    /// A checked public inline declaration exposes this closure to callers in other packages.
    pub public_inline: bool,
    /// The closure is part of a non-private inline declaration's published ABI. This is distinct
    /// from [`Self::public_inline`]: a private inline default still needs a public JVM class for
    /// cross-package module calls, but does not receive Kotlin's public-ABI metadata flag.
    pub public_inline_abi: bool,
    /// The class originates in an `inline` function, so kotlinc gives both its declaration class
    /// and any call-site-regenerated specialization the declaration's identity source map
    /// (`visitSMAP(…, intoInline = true)`).
    pub inline_origin: bool,
    /// The closure's semantic function type mentions a reified parameter of the inline declaration
    /// that exposes it. The JVM marks both singleton initialization and the default expression that
    /// loads it so an inliner regenerates the type-specialized class.
    pub requires_reification: bool,
    /// Source label of this lambda's extension receiver, before JVM realization removes the
    /// implementation's lambda-origin record. `None` means kotlinc's unlabeled `<this>` spelling;
    /// a backend formats a present label at the local-variable boundary.
    pub extension_receiver_label: Option<String>,
    pub invoke: FunId,
    /// The lambda's function type: the class's `FunctionN` and its generic supertype.
    pub function_type: Ty,
    /// The class implements the raw `FunctionN` with no generic `Signature`. kotlinc's
    /// `IrTypeMapper.writeGenericType` skips the generics when
    /// `hasNothingInNonContravariantPosition(supertype)` holds: a `Nothing?` argument anywhere, or
    /// a `Nothing` result (`FunctionN`'s result parameter is `out`; its value parameters are `in`,
    /// where a non-null `Nothing` keeps the generic supertype, written as a star). See
    /// `crate::jvm::lambda_classes`.
    pub raw_supertype: bool,
    /// What each field captures, in field order.
    pub captures: Vec<IrLambdaCapture>,
    /// Field ordinal and exact JVM holder identity of each captured mutable cell. Lambda
    /// realization records both before it consumes the shared-capture parameter ordinals; later
    /// classfile preparation distinguishes declaration-owned fields from transferred inline
    /// captures without reconstructing either fact from names or erased descriptors.
    pub shared_capture_holders: Vec<(u32, TypeName)>,
    /// The origins of the implicit receivers the lambda captured, which
    /// [`IrLambdaCapture::Receiver`] indexes; the lambda's own record, which `invoke` no longer has.
    pub captured_receivers: Vec<IrCapturedReceiver>,
    /// Where the lambda was lifted from, which `invoke` no longer records: a target that realizes
    /// that declaration differently (a value-class member as a static) names a captured receiver
    /// after that realization.
    pub lifting_root: Option<IrLiftingRoot>,
    /// The exact lambda step whose declaration scope this class realizes. Lifted local
    /// declarations use it to move with `invoke` and take their names from that scope; unlike
    /// [`Self::lifting_root`], this is the innermost lambda rather than the outermost lifting step.
    pub lifting_scope: Option<IrLiftingRoot>,
    /// What the erased `FunctionN.invoke` bridge adapts, once `invoke` has its physical signature.
    pub bridge: IrInvokeBridge,
    /// The source lambda form whose reflection record this class carries. A `-Xlambdas=class`
    /// lambda also extends `kotlin.jvm.internal.Lambda`; a SAM-converted source lambda keeps this
    /// origin for metadata while its class extends `Object`. `None` for generated adapters and
    /// classes the runtime factory forces without a source-lambda body. The origin is kept here
    /// because realization moves the implementation out of the lambda-origin table.
    pub lambda_origin: Option<IrLambdaOrigin>,
    /// The functional interface the class implements in place of `FunctionN`, for a SAM-converted
    /// lambda: `invoke` is then that interface's method, under the method's name, and the bridge
    /// adapts the method's declared shape rather than `FunctionN.invoke`.
    pub sam: Option<Box<IrSamTarget>>,
    /// A synthesized callable-reference implementation, rather than a source SAM lambda.
    /// Its class is synthetic and captures enclosing formals without redeclaring SAM formals.
    pub sam_reference: bool,
    /// The callable reference a Kotlin fun interface was converted from, when this class is that
    /// conversion: it implements `FunctionAdapter`, whose delegate is a runtime reference built
    /// from this identity, and its interface method is the reference's own adapter.
    pub function_delegate: Option<Box<IrFunctionDelegate>>,
}

/// A value class whose carrier a fused fun-interface class stores in a bound field and must box
/// through `box-impl` before passing it as an `Object` to its `FunctionAdapter` delegate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DelegateBoundValueClass {
    pub value_class: TypeName,
    pub nullable: bool,
}

/// The callable reference a fused fun-interface class reflects as its `FunctionAdapter` delegate,
/// together with the value-class boxing each stored bound field requires before reaching
/// `FunctionReferenceImpl` / `AdaptedFunctionReference`.
#[derive(Clone, Debug)]
pub struct IrFunctionDelegate {
    pub reference: FuncRef,
    pub bound_field_boxes: Vec<Option<DelegateBoundValueClass>>,
}

/// One captured value a lambda class stores in a field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IrLambdaCapture {
    /// A captured local value, by its source name, and whether an inline specialization
    /// transferred it from a supplied lambda into the regenerated declaration closure.
    Value {
        source_name: Box<str>,
        inlined: bool,
        /// The value is a `crossinline` parameter of the inline function the lambda is written
        /// in, captured directly or through an enclosing class's capture of it.
        crossinline: bool,
    },
    /// A captured implicit receiver, by its position among [`IrLambdaClass::captured_receivers`].
    Receiver(u32),
    /// A receiver captured through a source constructor's logical prefix, before `this` exists.
    /// Keep the original declaration identity when copies change their own constructor transport.
    ConstructorReceiver {
        owner: crate::fir::DeclarationId,
        parameter: u32,
    },
}

/// How an erased `FunctionN.invoke(Object…)Object` reaches a class's own specialized `invoke`.
/// `param_tys`/`ret_ty` are the logical function-type signature. Per parameter, `unbox_params`
/// names the value class whose box arrives where `invoke` takes its carrier, and
/// `unbox_param_nullable` whether that box may be null. `box_ret` names the value class whose
/// carrier `invoke` returns where the bridge returns its box. `invoke_renamed` records that the
/// specialized `invoke` took a mangled name, so a bridge is needed even when the descriptors agree.
#[derive(Clone, Debug)]
pub struct IrInvokeBridge {
    pub param_tys: Vec<Ty>,
    pub ret_ty: Ty,
    pub unbox_params: Vec<Option<TypeName>>,
    pub unbox_param_nullable: Vec<bool>,
    pub box_ret: Option<TypeName>,
    pub invoke_renamed: bool,
}

impl IrInvokeBridge {
    /// A bridge over the logical signature alone, before any representation pass adapts it.
    pub fn logical(param_tys: Vec<Ty>, ret_ty: Ty) -> Self {
        Self {
            param_tys,
            ret_ty,
            unbox_params: Vec::new(),
            unbox_param_nullable: Vec::new(),
            box_ret: None,
            invoke_renamed: false,
        }
    }
}

/// The class a target writes for function values converted to one fun interface: shared by every
/// such conversion in the file, it holds the value in its one field, and `method` implements the
/// interface's single method by calling the value's `invoke`.
#[derive(Clone, Debug)]
pub struct IrSamWrapperClass {
    pub interface: TypeName,
    pub method: FunId,
    /// This generated method's primitive semantic result is a boxed JVM result.
    pub boxes_primitive_result: bool,
    /// Logical value-parameter count of a suspend method; its function field adds a continuation.
    pub suspend_arity: Option<u8>,
    /// An inline declaration exposes this generated class to its inlined call sites.
    pub public_inline: bool,
    /// A Kotlin fun interface also implements `FunctionAdapter` so two wrappers of one function
    /// compare equal. A Java interface under `-Xsam-conversions=class` implements only itself.
    pub function_adapter: bool,
}
