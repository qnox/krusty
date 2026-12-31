# Regressions that come from the Kotlin compiler test suite

Most files in `tests/box_regressions/` were written for krusty. The ones below are copies of cases from the
JetBrains/Kotlin compiler test suite, `compiler/testData/codegen/box/`, kept under a name that
says what they pin. They are licensed under the Apache License 2.0 (copyright JetBrains s.r.o. and
Kotlin Programming Language contributors). "Copy" means the program is the upstream one apart from
comments and whitespace; "near copy" means a few lines differ. Paths are relative
to `tests/box_regressions/` and to `compiler/testData/codegen/box/` at Kotlin v2.5.0.

When a case from that suite is added there, add its row.

Two checker fixtures are copies as well:
`src/fir/body_check/local_class_tests/fixtures/localSuperclassOuterCapture.kt` is
`closures/captureInSuperConstructorCall/kt4174.kt`, and `receiverConstructorProjection.kt` beside
it is `extensionFunctions/kt23675.kt`.

| File | Upstream case | |
|---|---|---|
| `aContravariantReceiverInfersAnAnonymousGenericExtensionResult.kt` | `objects/anonymousObjectAndContrvariantProjection.kt` | copy |
| `aNullableFunctionValueStaysNullAsAFunInterface.kt` | `funInterface/nullableSam.kt` | copy |
| `aPrivateConstructorOverAValueClassRuns.kt` | `inlineClasses/hiddenConstructor/privateConstructor.kt` | copy |
| `annotationRearrangedDefaultArguments.kt` | `annotations/instances/rearrangedArgumentsInAnnotationCall.kt` | copy |
| `arraySortedProjectedReceiver.kt` | `regressions/kt5056.kt` | copy |
| `boundTypeParameterInSupertype.kt` | `functions/localFunctions/boundTypeParameterInSupertype.kt` | copy |
| `breakInALoopConditionTargetsTheEnclosingLoop.kt` | `controlStructures/breakContinueInExpressions/breakInLoopConditions.kt` | copy |
| `companionLateinitReadFromTheOuterClassThrows.kt` | `properties/lateinit/accessorException.kt` | copy |
| `contextParameters/contextualJvmStaticObjectProperty.kt` | `contextParameters/callableReferences/contextual/jvmStaticObjectProperty.kt` | copy |
| `deepInnerClassInEnumEntryClass2.kt` | `enum/deepInnerClassInEnumEntryClass2.kt` | copy |
| `enumEntryInitMayAssignADeferredValAfterALocalFunction.kt` | `enum/kt7257_namedLocalFun.kt` | near copy |
| `funInterfaceReferenceContextsAndReceiver.kt` | `contextParameters/callableReferences/contextual/funInterfaceEquality.kt` | copy |
| `genericInlineExtensionWithFunParamsCalledCrossFile.kt` | `contracts/kt47300.kt` | copy |
| `inheritedDefaultDeclarationMetadata.kt` | `defaultArguments/complexInheritance.kt` | copy |
| `inlineCrossinlineLambdaAcrossFiles.kt` | `contextParameters/inlineAnonymousParameter.kt` | copy |
| `inlineFunConstructingSealedNestedClassCrossFile.kt` | `nullCheckOptimization/trivialInstanceOf.kt` | copy |
| `inlineTryCatchStackSpillAcrossFiles.kt` | `controlStructures/tryCatchInExpressions/kt17572.kt` | copy |
| `localFunctionReferenceInInlineLambdaCopies.kt` | `callableReference/function/local/withValueArguments.kt` | copy |
| `localInnerSuperclassProjection.kt` | `innerNested/superConstructorCall/objectExtendsInnerOfLocalWithCapture.kt` | copy |
| `longAsIndexConstantConversion.kt` | `arrays/longAsIndex.kt` | copy |
| `multimodule/actualDelegatesInheritedDefault.kt` | `multiplatform/k2/complexInheritanceWithDelegation.kt` | copy |
| `multimodule/fragmentedExpectRefinement.kt` | `multiplatform/k2/expectRefinement.kt` | near copy |
| `notNullDelegateLocalCapture.kt` | `delegatedProperty/local/kt23117.kt` | copy |
