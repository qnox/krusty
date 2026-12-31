package krusty.pluginhost

import org.jetbrains.kotlin.backend.jvm.overrides.IrJavaIncompatibilityRulesOverridabilityCondition
import org.jetbrains.kotlin.descriptors.ClassKind
import org.jetbrains.kotlin.descriptors.DescriptorVisibilities
import org.jetbrains.kotlin.descriptors.DescriptorVisibility
import org.jetbrains.kotlin.descriptors.Modality
import org.jetbrains.kotlin.descriptors.ModuleDescriptor
import org.jetbrains.kotlin.fir.pipeline.Fir2IrActualizedResult
import org.jetbrains.kotlin.ir.IrStatement
import org.jetbrains.kotlin.ir.builders.declarations.addValueParameter
import org.jetbrains.kotlin.ir.builders.declarations.buildClass
import org.jetbrains.kotlin.ir.builders.declarations.buildConstructor
import org.jetbrains.kotlin.ir.builders.declarations.buildField
import org.jetbrains.kotlin.ir.builders.declarations.buildFun
import org.jetbrains.kotlin.ir.builders.declarations.buildProperty
import org.jetbrains.kotlin.ir.builders.declarations.buildReceiverParameter
import org.jetbrains.kotlin.ir.builders.declarations.buildVariable
import org.jetbrains.kotlin.ir.declarations.IrAnonymousInitializer
import org.jetbrains.kotlin.ir.declarations.IrClass
import org.jetbrains.kotlin.ir.declarations.IrDeclarationOrigin
import org.jetbrains.kotlin.ir.declarations.IrFile
import org.jetbrains.kotlin.ir.declarations.IrOverridableDeclaration
import org.jetbrains.kotlin.ir.declarations.IrParameterKind
import org.jetbrains.kotlin.ir.declarations.IrProperty
import org.jetbrains.kotlin.ir.declarations.IrSimpleFunction
import org.jetbrains.kotlin.ir.declarations.IrValueParameter
import org.jetbrains.kotlin.ir.declarations.IrFunction
import org.jetbrains.kotlin.ir.declarations.IrValueDeclaration
import org.jetbrains.kotlin.ir.declarations.IrVariable
import org.jetbrains.kotlin.ir.expressions.impl.IrClassReferenceImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrGetEnumValueImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrVarargImpl
import org.jetbrains.kotlin.ir.declarations.IrEnumEntry
import org.jetbrains.kotlin.ir.util.getArrayElementType
import org.jetbrains.kotlin.ir.types.typeWith
import org.jetbrains.kotlin.ir.util.render
import org.jetbrains.kotlin.ir.expressions.IrAnnotation
import org.jetbrains.kotlin.ir.expressions.impl.IrAnnotationImpl
import org.jetbrains.kotlin.ir.expressions.impl.fromSymbolOwner
import org.jetbrains.kotlin.ir.expressions.IrBlockBody
import org.jetbrains.kotlin.ir.expressions.IrBranch
import org.jetbrains.kotlin.ir.expressions.IrCatch
import org.jetbrains.kotlin.ir.expressions.IrExpression
import org.jetbrains.kotlin.ir.expressions.IrStatementOrigin
import org.jetbrains.kotlin.ir.expressions.IrTypeOperator
import org.jetbrains.kotlin.ir.expressions.impl.IrBlockImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrBranchImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrCallImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrCatchImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrConstImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrDelegatingConstructorCallImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrFunctionExpressionImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrGetFieldImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrGetObjectValueImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrGetValueImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrInstanceInitializerCallImpl
import org.jetbrains.kotlin.ir.symbols.impl.IrAnonymousInitializerSymbolImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrReturnImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrSetFieldImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrSetValueImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrStringConcatenationImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrThrowImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrTryImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrTypeOperatorCallImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrWhenImpl
import org.jetbrains.kotlin.ir.overrides.FakeOverrideBuilderStrategy
import org.jetbrains.kotlin.ir.overrides.IrFakeOverrideBuilder
import org.jetbrains.kotlin.ir.symbols.IrClassSymbol
import org.jetbrains.kotlin.ir.symbols.IrSimpleFunctionSymbol
import org.jetbrains.kotlin.ir.types.IrType
import org.jetbrains.kotlin.ir.types.addAnnotations
import org.jetbrains.kotlin.ir.types.IrTypeArgument
import org.jetbrains.kotlin.ir.types.IrTypeSystemContextImpl
import org.jetbrains.kotlin.ir.types.classOrNull
import org.jetbrains.kotlin.ir.types.createType
import org.jetbrains.kotlin.ir.types.defaultType
import org.jetbrains.kotlin.ir.types.impl.IrStarProjectionImpl
import org.jetbrains.kotlin.ir.types.impl.makeTypeProjection
import org.jetbrains.kotlin.ir.util.NaiveSourceBasedFileEntryImpl
import org.jetbrains.kotlin.ir.util.classId
import org.jetbrains.kotlin.ir.util.classIdOrFail
import org.jetbrains.kotlin.ir.util.constructors
import org.jetbrains.kotlin.ir.util.defaultType
import org.jetbrains.kotlin.ir.util.createThisReceiverParameter
import org.jetbrains.kotlin.ir.util.parentAsClass
import org.jetbrains.kotlin.ir.util.patchDeclarationParents
import org.jetbrains.kotlin.ir.symbols.IrFunctionSymbol
import org.jetbrains.kotlin.ir.symbols.IrConstructorSymbol
import org.jetbrains.kotlin.ir.expressions.impl.IrConstructorCallImpl
import org.jetbrains.kotlin.ir.declarations.IrConstructor
import org.jetbrains.kotlin.ir.expressions.IrBreakContinue
import org.jetbrains.kotlin.ir.expressions.IrLoop
import org.jetbrains.kotlin.ir.expressions.impl.IrBreakImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrCompositeImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrContinueImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrDoWhileLoopImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrWhileLoopImpl
import org.jetbrains.kotlin.name.ClassId
import org.jetbrains.kotlin.name.FqName
import org.jetbrains.kotlin.name.Name
import java.io.DataInputStream
import java.io.File
import org.jetbrains.kotlin.KtInMemoryTextSourceFile
import org.jetbrains.kotlin.fir.backend.FirMetadataSource
import org.jetbrains.kotlin.fir.builder.buildPackageDirective
import org.jetbrains.kotlin.fir.declarations.FirDeclarationOrigin
import org.jetbrains.kotlin.fir.declarations.builder.buildFile
import org.jetbrains.kotlin.fir.moduleData

/**
 * Builds a module's IR, read from krusty's framing (`crates/krusty-plugin-host/src/protocol/module_ir.rs`),
 * in [ir]'s session, the way kotlinc's fir2ir builds a module's sources: every declaration first, so
 * a body can call any function or name any class of the module, then every body.
 */
internal class ModuleBuilder(private val ir: Fir2IrActualizedResult) {
    private val builtIns = ir.irBuiltIns
    private val factory = ir.pluginContext.irFactory
    /** The loops being built, outermost first, which a jump names by its depth among them. */
    private val loops = ArrayList<IrLoop>()

    /** The module's top-level functions, by file and then by position in it, as krusty numbers them. */
    private val functions = mutableListOf<List<IrSimpleFunction>>()

    /** Maps JVM alias-resolved `ClassId`s back to the class `ClassId` krusty sent. */
    val remappedClasses = HashMap<ClassId, ClassId>()

    /** The module's classes, by file and then by position in it. */
    private val classes = mutableListOf<List<IrClass>>()

    /** The module's member functions, by file, class, and position in that class. */
    private val memberFunctions = mutableListOf<List<List<IrSimpleFunction>>>()
    private val defaults = mutableListOf<PendingDefault>()

    /** The module's top-level properties, by file and then by position in it. */
    private val properties = mutableListOf<List<IrProperty>>()

    /** The module's primary constructors, by file and class; an interface has none. */
    private val constructors = mutableListOf<List<IrConstructorSymbol?>>()

    /** The module's secondary constructors, by file, class, and position among that class's. */
    private val secondaryConstructors = mutableListOf<List<List<IrConstructorSymbol>>>()

    /** The module's member properties, by file, class, and position in that class. */
    private val memberProperties = mutableListOf<List<List<IrProperty>>>()

    /** Top-level classes declared in this module, keyed by [ClassId] before types/bodies are built. */
    private val classesById = HashMap<ClassId, IrClassSymbol>()

    /**
     * Reads the module's files and builds them, unattached to the session's module: each file, in
     * krusty's order, with the text krusty sent for it.
     */
    fun read(input: DataInputStream): Map<IrFile, String> {
        val pendingFiles = input.readList { readPendingFile() }
        val builtBodies = mutableListOf<Pair<IrSimpleFunction, BodyReader>>()
        val initializers = mutableListOf<PendingInitializer>()
        val constructorBodies = mutableListOf<Pair<IrConstructor, BodyReader>>()
        val initializerBlocks = mutableListOf<Pair<IrAnonymousInitializer, BodyReader>>()
        val initializerScopes = mutableMapOf<IrAnonymousInitializer, List<IrValueDeclaration>>()
        for (pending in pendingFiles) {
            val fileFunctions = pending.functions.map { fn ->
                val function = buildFunctionShell(fn, pending.file, null)
                fn.body?.let { builtBodies += function to it }
                function
            }
            functions += fileFunctions
            val fileMemberProperties = mutableListOf<List<IrProperty>>()
            val fileConstructors = mutableListOf<IrConstructorSymbol?>()
            val fileSecondaryConstructors = mutableListOf<List<IrConstructorSymbol>>()
            val fileMemberFunctions = mutableListOf<List<IrSimpleFunction>>()
            val fileClasses = pending.classes.map { pendingClass ->
                val irClass = pendingClass.irClass
                irClass.superTypes = pendingClass.superTypes.map { it(null) }
                irClass.annotations = pendingClass.annotations.map { it() }
                // As kotlinc has it, a class's initializers see its `this`, then its constructor's parameters.
                val scope = mutableListOf<IrValueDeclaration>(irClass.thisReceiver!!)
                val constructor = pendingClass.constructor?.let { buildPrimaryConstructor(it, irClass) }
                fileSecondaryConstructors += pendingClass.secondaryConstructors.map { secondary ->
                    val shell = buildConstructorShell(secondary.constructor, irClass, primary = false)
                    constructorBodies += shell to secondary.body
                    irClass.declarations += shell
                    shell.symbol
                }
                if (constructor != null) {
                    scope += constructor.parameters
                    irClass.declarations += constructor
                }
                fileConstructors += constructor?.symbol
                val classProperties = pendingClass.properties.map { pending ->
                    val property = buildPropertyShell(pending, irClass, irClass, scope, initializers)
                    irClass.declarations += property
                    property
                }
                for (initializer in pendingClass.initializers) {
                    val block = factory.createAnonymousInitializer(
                        initializer.start,
                        initializer.end,
                        IrDeclarationOrigin.DEFINED,
                        IrAnonymousInitializerSymbolImpl(),
                    )
                    block.parent = irClass
                    initializerBlocks += block to initializer.body
                    initializerScopes[block] = scope
                    irClass.declarations += block
                }
                val classFunctions = pendingClass.functions.map { fn ->
                    val function = buildFunctionShell(fn, irClass, irClass)
                    fn.body?.let { builtBodies += function to it }
                    irClass.declarations += function
                    function
                }
                irClass.declarations.sortBy { if (it.startOffset < 0) Int.MAX_VALUE else it.startOffset }
                fileMemberFunctions += classFunctions
                fileMemberProperties += classProperties
                irClass
            }
            classes += fileClasses
            memberFunctions += fileMemberFunctions
            memberProperties += fileMemberProperties
            constructors += fileConstructors
            secondaryConstructors += fileSecondaryConstructors
            val fileProperties = pending.properties.map { property ->
                buildPropertyShell(property, pending.file, null, emptyList(), initializers)
            }
            properties += fileProperties
            pending.file.declarations +=
                (fileFunctions + fileProperties + fileClasses.filter { it.parent == pending.file })
                    .sortedBy { it.startOffset }
        }
        addFakeOverrides(classes.flatten())
        for ((function, body) in builtBodies) {
            function.body = body.build(function)
        }
        for ((constructor, body) in constructorBodies) {
            val values = mutableListOf<IrValueDeclaration>(constructor.parentAsClass.thisReceiver!!)
            values += constructor.parameters
            constructor.body = body.buildInScope(constructor, values)
        }
        for ((block, body) in initializerBlocks) {
            val irClass = block.parentAsClass
            // The body is built as a constructor's, which runs it; what it declares belongs to the class.
            val constructor = irClass.declarations.filterIsInstance<IrConstructor>().first()
            block.body = body.buildInScope(constructor, initializerScopes.getValue(block).toMutableList())
            block.body.patchDeclarationParents(irClass)
        }
        for (initializer in initializers) initializer.build()
        for (default in defaults) default.build()
        return pendingFiles.associate { pending -> pending.file to texts.getValue(pending.file) }
    }

    private fun buildFunctionShell(
        pending: PendingFunction,
        parent: org.jetbrains.kotlin.ir.declarations.IrDeclarationParent,
        ownerClass: IrClass?,
    ): IrSimpleFunction {
        val function = factory.buildFun {
            startOffset = pending.start
            endOffset = pending.end
            name = Name.identifier(pending.name)
            visibility = pending.visibility
            origin = pending.generatedBy?.let { IrDeclarationOrigin.GeneratedByPlugin(DeclarationKeys.key(it)) }
                ?: IrDeclarationOrigin.DEFINED
            modality = pending.modality
            isOperator = pending.isOperator
            isInfix = pending.isInfix
        }
        function.parent = parent
        function.annotations = pending.annotations.map { it() }
        if (ownerClass != null) {
            function.parameters += function.buildReceiverParameter {
                startOffset = pending.start
                endOffset = pending.end
                type = ownerClass.symbol.defaultType
                origin = IrDeclarationOrigin.DEFINED
            }
        }
        for (parameter in pending.parameters) {
            val declared = function.addValueParameter {
                startOffset = parameter.start
                endOffset = parameter.end
                name = Name.identifier(parameter.name)
                type = parameter.type(function)
            }
            declared.annotations = parameter.annotations.map { it() }
            parameter.default?.let { defaults += PendingDefault(function, declared, null, it) }
        }
        function.returnType = pending.returnType(function)
        return function
    }

    /** The primary constructor kotlinc builds: it calls `Any`'s, then runs the class's initializers. */
    private fun buildConstructorShell(pending: PendingConstructor, irClass: IrClass, primary: Boolean): IrConstructor {
        val constructor = factory.buildConstructor {
            startOffset = pending.start
            endOffset = pending.end
            origin = IrDeclarationOrigin.DEFINED
            visibility = pending.visibility
            returnType = irClass.symbol.defaultType
            isPrimary = primary
        }
        constructor.parent = irClass
        constructor.annotations = pending.annotations.map { it() }
        for (parameter in pending.parameters) {
            val declared = constructor.addValueParameter {
                startOffset = parameter.start
                endOffset = parameter.end
                name = Name.identifier(parameter.name)
                type = parameter.type(null)
            }
            declared.annotations = parameter.annotations.map { it() }
            parameter.default?.let { defaults += PendingDefault(constructor, declared, irClass.thisReceiver!!, it) }
        }
        return constructor
    }

    private fun buildPrimaryConstructor(pending: PendingConstructor, irClass: IrClass): IrConstructor {
        val constructor = buildConstructorShell(pending, irClass, primary = true)
        val anyConstructor = builtIns.anyClass.owner.constructors.single().symbol
        constructor.body = factory.createBlockBody(pending.start, pending.end).also { block ->
            block.statements += IrDelegatingConstructorCallImpl(
                irClass.startOffset,
                irClass.endOffset,
                builtIns.unitType,
                anyConstructor,
                0,
                null,
            )
            block.statements += IrInstanceInitializerCallImpl(
                irClass.startOffset,
                irClass.endOffset,
                irClass.symbol,
                builtIns.unitType,
            )
        }
        return constructor
    }

    /**
     * A property with the default accessors fir2ir gives it: over a backing field, whose
     * initializer is left to [initializers] so it can read any declaration of the module, or, when
     * it is abstract, without bodies.
     */
    private fun buildPropertyShell(
        pending: PendingProperty,
        parent: org.jetbrains.kotlin.ir.declarations.IrDeclarationParent,
        ownerClass: IrClass?,
        scope: List<IrValueDeclaration>,
        initializers: MutableList<PendingInitializer>,
    ): IrProperty {
        val property = factory.buildProperty {
            startOffset = pending.start
            endOffset = pending.end
            name = Name.identifier(pending.name)
            visibility = pending.visibility
            modality = pending.modality
            isVar = pending.mutable
            isConst = pending.constant
            origin = IrDeclarationOrigin.DEFINED
        }
        property.parent = parent
        property.annotations = pending.annotations.map { it() }
        val getter = buildAccessor(pending, property, parent, ownerClass, "<get-${pending.name}>")
        val type = pending.type(getter)
        getter.returnType = type
        getter.annotations = pending.getterAnnotations.map { it() }
        property.getter = getter
        val setter = if (pending.mutable) {
            buildAccessor(pending, property, parent, ownerClass, "<set-${pending.name}>")
        } else {
            null
        }
        val value = setter?.addValueParameter {
            startOffset = pending.accessorStart
            endOffset = pending.accessorEnd
            name = Name.special("<set-?>")
            this.type = type
            origin = IrDeclarationOrigin.DEFINED
        }
        if (setter != null) {
            setter.returnType = builtIns.unitType
            setter.annotations = pending.setterAnnotations.map { it() }
            property.setter = setter
        }
        // Every other property has a field, which without an initializer a constructor assigns.
        if (pending.modality == Modality.ABSTRACT) return property
        val field = factory.buildField {
            startOffset = pending.start
            endOffset = pending.end
            name = Name.identifier(pending.name)
            this.type = type
            // Java reads a `const val` through its field, which has the property's visibility.
            visibility = if (pending.constant) pending.visibility else DescriptorVisibilities.PRIVATE
            isFinal = !pending.mutable
            isStatic = ownerClass == null
            origin = IrDeclarationOrigin.PROPERTY_BACKING_FIELD
        }
        field.parent = parent
        field.annotations = pending.fieldAnnotations.map { it() }
        field.correspondingPropertySymbol = property.symbol
        property.backingField = field
        getter.body = factory.createBlockBody(pending.accessorStart, pending.accessorEnd).also { block ->
            block.statements += IrReturnImpl(
                pending.accessorStart,
                pending.accessorEnd,
                builtIns.nothingType,
                getter.symbol,
                IrGetFieldImpl(
                    pending.accessorStart, pending.accessorEnd, field.symbol, type, receiver(getter, pending),
                ),
            )
        }
        if (setter != null && value != null) {
            setter.body = factory.createBlockBody(pending.accessorStart, pending.accessorEnd).also { block ->
                block.statements += IrSetFieldImpl(
                    pending.accessorStart,
                    pending.accessorEnd,
                    field.symbol,
                    receiver(setter, pending),
                    IrGetValueImpl(pending.accessorStart, pending.accessorEnd, value.symbol, null),
                    builtIns.unitType,
                )
            }
        }
        pending.initializer?.let { initializers += PendingInitializer(field, getter, scope, it) }
        return property
    }

    private fun buildAccessor(
        pending: PendingProperty,
        property: IrProperty,
        parent: org.jetbrains.kotlin.ir.declarations.IrDeclarationParent,
        ownerClass: IrClass?,
        accessorName: String,
    ): IrSimpleFunction {
        val accessor = factory.buildFun {
            startOffset = pending.accessorStart
            endOffset = pending.accessorEnd
            name = Name.special(accessorName)
            visibility = pending.visibility
            origin = IrDeclarationOrigin.DEFAULT_PROPERTY_ACCESSOR
            modality = pending.modality
        }
        accessor.parent = parent
        accessor.correspondingPropertySymbol = property.symbol
        if (ownerClass != null) {
            accessor.parameters += accessor.buildReceiverParameter {
                startOffset = pending.accessorStart
                endOffset = pending.accessorEnd
                type = ownerClass.symbol.defaultType
                origin = IrDeclarationOrigin.DEFINED
            }
        }
        return accessor
    }

    private fun receiver(accessor: IrSimpleFunction, pending: PendingProperty): IrExpression? =
        accessor.parameters.firstOrNull { it.kind == IrParameterKind.DispatchReceiver }?.let {
            IrGetValueImpl(pending.accessorStart, pending.accessorEnd, it.symbol, null)
        }

    /**
     * A parameter's default value, built once every declaration it can name exists. It reads the
     * values the body does: the class's `this` or the dispatch receiver, then the parameters.
     */
    private inner class PendingDefault(
        private val function: IrFunction,
        private val parameter: IrValueParameter,
        private val receiver: IrValueParameter?,
        private val default: Node,
    ) {
        fun build() {
            val values = mutableListOf<IrValueDeclaration>()
            receiver?.let { values += it }
            values += function.parameters
            val value = default.expression(function, values)
            value.patchDeclarationParents(function)
            parameter.defaultValue = factory.createExpressionBody(value.startOffset, value.endOffset, value)
        }
    }

    private inner class PendingInitializer(
        private val field: org.jetbrains.kotlin.ir.declarations.IrField,
        private val getter: IrSimpleFunction,
        private val scope: List<IrValueDeclaration>,
        private val initializer: Node,
    ) {
        fun build() {
            val value = initializer.expression(getter, scope.toMutableList())
            // As fir2ir has it, what the initializer declares belongs to the backing field, not the getter.
            value.patchDeclarationParents(field)
            field.initializer = factory.createExpressionBody(value.startOffset, value.endOffset, value)
        }
    }

    private class PendingProperty(
        val start: Int,
        val end: Int,
        val accessorStart: Int,
        val accessorEnd: Int,
        val name: String,
        val visibility: DescriptorVisibility,
        val modality: Modality,
        val mutable: Boolean,
        val constant: Boolean,
        val type: (IrFunction?) -> IrType,
        val initializer: Node?,
        val annotations: List<() -> IrAnnotation>,
        val fieldAnnotations: List<() -> IrAnnotation>,
        val getterAnnotations: List<() -> IrAnnotation>,
        val setterAnnotations: List<() -> IrAnnotation>,
    )

    private fun DataInputStream.readPendingProperty(): PendingProperty {
        val start = readInt()
        val end = readInt()
        val accessorStart = readInt()
        val accessorEnd = readInt()
        val name = readString()
        val visibility = readVisibility()
        val modality = readModality()
        val mutable = readBoolean()
        val constant = readBoolean()
        val type = readTypeNode()
        val initializer = readOptionalExpression()
        fun annotations() = readList { readAnnotation(start, end) }
        return PendingProperty(
            start, end, accessorStart, accessorEnd, name, visibility, modality, mutable, constant, type,
            initializer,
            annotations(), annotations(), annotations(), annotations(),
        )
    }

    private class PendingFile(
        val file: IrFile,
        val functions: List<PendingFunction>,
        val properties: List<PendingProperty>,
        val classes: List<PendingClass>,
    )

    private class PendingClass(
        val irClass: IrClass,
        val superTypes: List<(IrFunction?) -> IrType>,
        val annotations: List<() -> IrAnnotation>,
        val constructor: PendingConstructor?,
        val secondaryConstructors: List<PendingSecondaryConstructor>,
        val initializers: List<PendingBlock>,
        val functions: List<PendingFunction>,
        val properties: List<PendingProperty>,
    )

    private class PendingConstructor(
        val start: Int,
        val end: Int,
        val visibility: DescriptorVisibility,
        val parameters: List<Parameter>,
        val annotations: List<() -> IrAnnotation>,
    )

    private class PendingBlock(val start: Int, val end: Int, val body: BodyReader)

    private class PendingSecondaryConstructor(val constructor: PendingConstructor, val body: BodyReader)

    private fun DataInputStream.readPendingConstructor(): PendingConstructor {
        val start = readInt()
        val end = readInt()
        return PendingConstructor(
            start,
            end,
            readVisibility(),
            readParameters(),
            readList { readAnnotation(start, end) },
        )
    }

    private class PendingFunction(
        val start: Int,
        val end: Int,
        val name: String,
        val visibility: DescriptorVisibility,
        val modality: Modality,
        val isOperator: Boolean,
        val isInfix: Boolean,
        /** The token of the declaration key a FIR generator declared the function with. */
        val generatedBy: String?,
        val parameters: List<Parameter>,
        val returnType: (IrFunction?) -> IrType,
        val annotations: List<() -> IrAnnotation>,
        /** Null for an abstract function, and for a generated one no extension has filled. */
        val body: BodyReader?,
    )

    private val texts = HashMap<IrFile, String>()

    /** A file with its top-level functions and class shells created before resolving types or bodies. */
    private fun DataInputStream.readPendingFile(): PendingFile {
        val path = readString()
        val packageName = readString()
        val text = readString()
        val lineStarts = listOf(0) + text.indices.filter { text[it] == '\n' }.map { it + 1 }
        val entry = NaiveSourceBasedFileEntryImpl(path, lineStarts.toIntArray(), text.length)
        val file = newIrFile(entry, FqName(packageName), ir.irModuleFragment)
        val fileName = File(path).name.ifEmpty { path }
        file.metadata = FirMetadataSource.File(
            buildFile {
                moduleData = ir.components.session.moduleData
                origin = FirDeclarationOrigin.Synthetic.PluginFile
                packageDirective = buildPackageDirective { packageFqName = FqName(packageName) }
                name = fileName
                sourceFile = KtInMemoryTextSourceFile(fileName, path, text)
            },
        )
        texts[file] = text
        val pendingFunctions = readList { readPendingFunction() }
        val pendingProperties = readList { readPendingProperty() }
        val pendingClasses = mutableListOf<PendingClass>()
        repeat(readInt()) { pendingClasses += readPendingClass(file, pendingClasses) }
        return PendingFile(file, pendingFunctions, pendingProperties, pendingClasses)
    }

    /** A class shell; [earlier] has the file's classes before it, its enclosing class among them. */
    private fun DataInputStream.readPendingClass(
        file: IrFile,
        earlier: List<PendingClass>,
    ): PendingClass {
        val start = readInt()
        val end = readInt()
        val name = readString()
        val outer = readInt().takeIf { it >= 0 }?.let { earlier[it] }
        val companion = readBoolean()
        val (kind, functional) = readClassKind()
        val visibility = readVisibility()
        val modality = readModality()
        val superTypes = readList { readTypeNode() }
        val annotations = readList { readAnnotation(start, end) }
        val constructor = if (readBoolean()) readPendingConstructor() else null
        val secondaryConstructors = readList {
            PendingSecondaryConstructor(readPendingConstructor(), BodyReader(readBody()))
        }
        val initializers = readList { PendingBlock(readInt(), readInt(), BodyReader(readBody())) }
        val pendingFunctions = readList { readPendingFunction() }
        val pendingProperties = readList { readPendingProperty() }
        val irClass = factory.buildClass {
            startOffset = start
            endOffset = end
            this.name = Name.identifier(name)
            this.kind = kind
            isFun = functional
            this.visibility = visibility
            this.modality = modality
            isCompanion = companion
            origin = IrDeclarationOrigin.DEFINED
        }
        if (outer == null) {
            irClass.parent = file
        } else {
            irClass.parent = outer.irClass
            outer.irClass.declarations += irClass
        }
        irClass.createThisReceiverParameter()
        classesById[irClass.classIdOrFail] = irClass.symbol
        return PendingClass(irClass, superTypes, annotations, constructor, secondaryConstructors, initializers, pendingFunctions, pendingProperties)
    }

    private fun DataInputStream.readPendingFunction(): PendingFunction {
        val start = readInt()
        val end = readInt()
        val name = readString()
        val visibility = readVisibility()
        val modality = readModality()
        val isOperator = readBoolean()
        val isInfix = readBoolean()
        val generatedBy = if (readBoolean()) readString() else null
        val parameters = readParameters()
        val returnType = readTypeNode()
        val annotations = readList { readAnnotation(start, end) }
        val body = if (readBoolean()) BodyReader(readBody()) else null
        return PendingFunction(
            start, end, name, visibility, modality, isOperator, isInfix, generatedBy, parameters, returnType, annotations, body,
        )
    }

    private fun DataInputStream.readParameters(): List<Parameter> =
        readList {
            val start = readInt()
            val end = readInt()
            Parameter(
                start, end, readString(), readTypeNode(), readList { readAnnotation(start, end) },
                readOptionalExpression(),
            )
        }

    private class Parameter(
        val start: Int,
        val end: Int,
        val name: String,
        val type: (IrFunction?) -> IrType,
        val annotations: List<() -> IrAnnotation>,
        /** Null for a parameter without a default value. */
        val default: Node?,
    )

    private fun DataInputStream.readVisibility(): DescriptorVisibility = when (val tag = readByte().toInt()) {
        0 -> DescriptorVisibilities.PUBLIC
        1 -> DescriptorVisibilities.INTERNAL
        2 -> DescriptorVisibilities.PRIVATE
        3 -> DescriptorVisibilities.PROTECTED
        else -> throw Refused("unknown visibility $tag")
    }

    private fun DataInputStream.readClassKind(): Pair<ClassKind, Boolean> = when (val tag = readByte().toInt()) {
        0 -> ClassKind.CLASS to false
        1 -> ClassKind.INTERFACE to false
        2 -> ClassKind.OBJECT to false
        3 -> ClassKind.INTERFACE to true
        else -> throw Refused("unknown class kind $tag")
    }

    private fun DataInputStream.readModality(): Modality = when (val tag = readByte().toInt()) {
        0 -> Modality.FINAL
        1 -> Modality.OPEN
        2 -> Modality.ABSTRACT
        else -> throw Refused("unknown modality $tag")
    }

    /** The fake override of [declared] in the class at [at], a file and a class in it. */
    private fun inherited(declared: IrSimpleFunction, at: Pair<Int, Int>): IrSimpleFunctionSymbol {
        val (file, classIndex) = at
        val heir = classes.getOrNull(file)?.getOrNull(classIndex)
            ?: throw Refused("the module has no class $classIndex in file $file")
        fun overrides(function: IrSimpleFunction): Boolean = function.overriddenSymbols.any {
            it == declared.symbol || overrides(it.owner)
        }
        val functions = heir.declarations.filterIsInstance<IrSimpleFunction>()
        val accessors = heir.declarations.filterIsInstance<IrProperty>()
            .flatMap { listOfNotNull(it.getter, it.setter) }
        return (functions + accessors)
            .singleOrNull { it.isFakeOverride && overrides(it) }?.symbol
            ?: throw Refused("${heir.name} inherits no ${declared.name}")
    }

    /**
     * Adds to each of [classes] the members it inherits, and records on those it declares what they
     * override, with the builder and the JVM rules kotlinc's fir2ir uses. A class of the module
     * gets its supertypes' members before it passes its own on.
     */
    private fun addFakeOverrides(classes: List<IrClass>) {
        val builder = IrFakeOverrideBuilder(
            IrTypeSystemContextImpl(builtIns),
            object : FakeOverrideBuilderStrategy.BindToPrivateSymbols() {
                override fun postProcessGeneratedFakeOverride(
                    fakeOverride: IrOverridableDeclaration<*>,
                    clazz: IrClass,
                ) {}

                override fun shouldSeeInternals(thisModule: ModuleDescriptor, memberModule: ModuleDescriptor) =
                    thisModule == memberModule
            },
            listOf(IrJavaIncompatibilityRulesOverridabilityCondition()),
        )
        val pending = classes.toHashSet()
        fun add(irClass: IrClass) {
            if (!pending.remove(irClass)) return
            for (superType in irClass.superTypes) superType.classOrNull?.let { add(it.owner) }
            builder.buildFakeOverridesForClass(irClass, false)
        }
        classes.forEach(::add)
    }

    companion object {
        private const val UNDEFINED_OFFSET = -1
        private const val SYNTHETIC_OFFSET = -2
    }

    /** A body as read, built once every function of the module is declared. */
    private inner class BodyReader(private val body: Body) {
        fun build(function: IrSimpleFunction): IrBlockBody {
            val values = function.parameters.toMutableList<IrValueDeclaration>()
            return buildInScope(function, values)
        }

        fun buildInScope(function: IrFunction, values: MutableList<IrValueDeclaration>): IrBlockBody =
            factory.createBlockBody(body.start, body.end).also { block ->
                block.statements += body.statements.map { it.build(function, values) }
            }
    }

    private inline fun <T> withScope(values: MutableList<IrValueDeclaration>, block: () -> T): T {
        val mark = values.size
        return try {
            block()
        } finally {
            while (values.size > mark) values.removeAt(values.lastIndex)
        }
    }

    // A body is read in full before it is built, since its calls may name functions declared later.
    private fun DataInputStream.readBody(): Body {
        val start = readInt()
        val end = readInt()
        return Body(start, end, readList { readStatement() })
    }

    private class Body(val start: Int, val end: Int, val statements: List<Node>)

    /** A statement or expression as read, built against its function and the values in scope. */
    private fun interface Node {
        fun build(function: IrFunction, values: MutableList<IrValueDeclaration>): IrStatement
    }

    private fun Node.expression(function: IrFunction, values: MutableList<IrValueDeclaration>) =
        build(function, values) as IrExpression

    private fun DataInputStream.readStatement(): Node = when (val tag = readByte().toInt()) {
        0 -> {
            val variable = readVariable()
            Node { function, values -> variable(function, values) }
        }
        1 -> readExpression()
        else -> throw Refused("unknown statement kind $tag")
    }

    private fun DataInputStream.readVariable(
        origin: IrDeclarationOrigin = IrDeclarationOrigin.DEFINED,
    ): (IrFunction, MutableList<IrValueDeclaration>) -> IrVariable {
        val start = readInt()
        val end = readInt()
        val name = readString()
        val type = readTypeNode()
        val mutable = readBoolean()
        val temporary = readBoolean()
        val initializer = readOptionalExpression()
        return { function, values ->
            val written = if (temporary) IrDeclarationOrigin.IR_TEMPORARY_VARIABLE else origin
            val variable = buildVariable(
                function, start, end, written, Name.identifier(name), type(function), mutable,
            )
            variable.initializer = initializer?.expression(function, values)
            values += variable
            variable
        }
    }

    private fun DataInputStream.readOptionalExpression(): Node? = if (readBoolean()) readExpression() else null

    private fun DataInputStream.readExpression(): Node {
        val start = readInt()
        val end = readInt()
        return when (val tag = readByte().toInt()) {
            0 -> {
                val constant = readConstant(start, end)
                Node { function, _ -> constant(function) }
            }
            1 -> {
                val id = readInt()
                Node { _, values -> IrGetValueImpl(start, end, value(values, id).symbol, null) }
            }
            2 -> {
                val id = readInt()
                val origin = readByte().toInt().let { if (it == 0) IrStatementOrigin.EQ else updateOrigin(it) }
                val to = readExpression()
                Node { function, values ->
                    IrSetValueImpl(
                        start, end, builtIns.unitType, value(values, id).symbol, to.expression(function, values),
                        origin,
                    )
                }
            }
            22 -> {
                val id = readInt()
                val origin = updateOrigin(readByte().toInt())
                Node { _, values -> IrGetValueImpl(start, end, value(values, id).symbol, origin) }
            }
            3 -> {
                val value = readExpression()
                Node { function, values ->
                    IrReturnImpl(start, end, builtIns.nothingType, function.symbol, value.expression(function, values))
                }
            }
            4 -> readCall(start, end)
            15 -> readCall(start, end, delegating = true)
            16 -> Node { function, _ ->
                val owner = (function as? IrConstructor)?.parentAsClass
                    ?: throw Refused("a class initializer call outside a constructor")
                IrInstanceInitializerCallImpl(start, end, owner.symbol, builtIns.unitType)
            }
            5 -> readBlock(start, end)
            6 -> readStringConcatenation(start, end)
            7 -> readFunctionExpression(start, end)
            8 -> readWhen(start, end)
            9 -> readThrow(start, end)
            19 -> readLoop(start, end)
            20 -> readJump(start, end) { loop -> IrBreakImpl(start, end, builtIns.nothingType, loop) }
            21 -> readJump(start, end) { loop -> IrContinueImpl(start, end, builtIns.nothingType, loop) }
            10 -> readTry(start, end)
            14 -> readTypeOperator(start, end)
            17 -> {
                val className = readClassName()
                val entry = readString()
                Node { _, _ -> enumValue(start, end, className, entry) }
            }
            18 -> {
                val file = readInt()
                val classIdx = if (readBoolean()) readInt() else null
                val index = readInt()
                val receiver = if (readBoolean()) readExpression() else null
                val value = readExpression()
                val qualified = readBoolean()
                Node { function, values ->
                    val field = property(file, classIdx, index).backingField
                        ?: throw Refused("the module's property $index in file $file has no backing field")
                    IrSetFieldImpl(
                        start,
                        end,
                        field.symbol,
                        receiver?.expression(function, values),
                        value.expression(function, values),
                        builtIns.unitType,
                        superQualifierSymbol = if (qualified) field.parentAsClass.symbol else null,
                    )
                }
            }
            11 -> {
                val className = readClassName()
                Node { _, _ ->
                    val symbol = resolveClassSymbol(className)
                    IrGetObjectValueImpl(start, end, symbol.createType(false, emptyList()), symbol)
                }
            }
            12 -> {
                val id = readInt()
                Node { _, values -> IrGetValueImpl(start, end, value(values, id).symbol, IrStatementOrigin.IMPLICIT_ARGUMENT) }
            }
            13 -> {
                val id = readInt()
                Node { _, values ->
                    IrGetValueImpl(start, end, value(values, id).symbol, IrStatementOrigin.INITIALIZE_PROPERTY_FROM_PARAMETER)
                }
            }
            else -> throw Refused("unknown expression kind $tag")
        }
    }

    private fun DataInputStream.readBlock(start: Int, end: Int): Node {
        val type = readTypeNode()
        val origin = when (val tag = readByte().toInt()) {
            0 -> null
            1 -> IrStatementOrigin.WHEN
            else -> updateOrigin(tag - 1)
        }
        val statements = readList { readStatement() }
        return Node { function, values ->
            withScope(values) {
                IrBlockImpl(start, end, type(function), origin, statements.map { it.build(function, values) })
            }
        }
    }

    private fun DataInputStream.readTypeOperator(start: Int, end: Int): Node {
        val operator = when (val tag = readByte().toInt()) {
            0 -> IrTypeOperator.INSTANCEOF
            1 -> IrTypeOperator.NOT_INSTANCEOF
            2 -> IrTypeOperator.CAST
            3 -> IrTypeOperator.SAFE_CAST
            4 -> IrTypeOperator.IMPLICIT_CAST
            5 -> IrTypeOperator.IMPLICIT_NOTNULL
            6 -> IrTypeOperator.IMPLICIT_COERCION_TO_UNIT
            else -> throw Refused("unknown type operator $tag")
        }
        val typeOperand = readTypeNode()
        val type = readTypeNode()
        val argument = readExpression()
        return Node { function, values ->
            IrTypeOperatorCallImpl(
                start, end, type(function), operator, typeOperand(function), argument.expression(function, values),
            )
        }
    }

    private fun DataInputStream.readStringConcatenation(start: Int, end: Int): Node {
        val arguments = readList { readExpression() }
        return Node { function, values ->
            IrStringConcatenationImpl(start, end, builtIns.stringType, arguments.map { it.expression(function, values) })
        }
    }

    private fun DataInputStream.readFunctionExpression(start: Int, end: Int): Node {
        val exprType = readTypeNode()
        val functionStart = readInt()
        val functionEnd = readInt()
        val parameters = readParameters()
        val returnType = readTypeNode()
        val body = BodyReader(readBody())
        return Node { enclosing, values ->
            val lambda = factory.buildFun {
                startOffset = functionStart
                endOffset = functionEnd
                name = Name.special("<anonymous>")
                visibility = DescriptorVisibilities.LOCAL
                origin = IrDeclarationOrigin.LOCAL_FUNCTION_FOR_LAMBDA
            }
            lambda.parent = enclosing
            for (parameter in parameters) {
                lambda.addValueParameter {
                    startOffset = parameter.start
                    endOffset = parameter.end
                    name = Name.identifier(parameter.name)
                    type = parameter.type(lambda)
                }.annotations = parameter.annotations.map { it() }
            }
            lambda.returnType = returnType(lambda)
            lambda.body = withScope(values) {
                values += lambda.parameters
                body.buildInScope(lambda, values)
            }
            IrFunctionExpressionImpl(start, end, exprType(enclosing), lambda, IrStatementOrigin.LAMBDA)
        }
    }

    private fun DataInputStream.readWhen(start: Int, end: Int): Node {
        val type = readTypeNode()
        val origin = readWhenOrigin()
        val branches = readList {
            Branch(readInt(), readInt(), readExpression(), readExpression())
        }
        return Node { function, values ->
            val builtBranches: List<IrBranch> = branches.map { branch ->
                IrBranchImpl(
                    branch.start,
                    branch.end,
                    branch.condition.expression(function, values),
                    branch.result.expression(function, values),
                )
            }
            IrWhenImpl(start, end, type(function), origin, builtBranches)
        }
    }

    private class Branch(val start: Int, val end: Int, val condition: Node, val result: Node)

    private fun DataInputStream.readWhenOrigin(): IrStatementOrigin? = when (val tag = readByte().toInt()) {
        0 -> null
        1 -> IrStatementOrigin.IF
        2 -> IrStatementOrigin.WHEN
        3 -> IrStatementOrigin.ANDAND
        4 -> IrStatementOrigin.OROR
        else -> throw Refused("unknown when origin $tag")
    }

    private fun DataInputStream.readJump(start: Int, end: Int, jump: (IrLoop) -> IrExpression): Node {
        val depth = readInt()
        return Node { _, _ ->
            val loop = loops.getOrNull(loops.lastIndex - depth)
                ?: throw Refused("a jump at $start-$end leaves a loop that is not there")
            // fir2ir labels a jump with its loop's label, written or not.
            jump(loop).also { (it as IrBreakContinue).label = loop.label }
        }
    }

    private fun DataInputStream.readLoop(start: Int, end: Int): Node {
        val postTest = readBoolean()
        val label = if (readBoolean()) readString() else null
        val leading = if (postTest) null else readExpression()
        var bracedStart = 0
        var bracedEnd = 0
        var expression: Node? = null
        var statements: List<Node>? = null
        when (val tag = readByte().toInt()) {
            0 -> {}
            1 -> expression = readExpression()
            2 -> {
                bracedStart = readInt()
                bracedEnd = readInt()
                statements = readList { readStatement() }
            }
            else -> throw Refused("unknown loop body $tag")
        }
        val condition = leading ?: readExpression()
        return Node { function, values ->
            val loop: IrLoop = if (postTest) {
                IrDoWhileLoopImpl(start, end, builtIns.unitType, IrStatementOrigin.DO_WHILE_LOOP)
            } else {
                IrWhileLoopImpl(start, end, builtIns.unitType, IrStatementOrigin.WHILE_LOOP)
            }
            loop.label = label
            // A `do`-`while`'s condition sees what its body declares.
            withScope(values) {
                if (!postTest) loop.condition = condition.expression(function, values)
                loops += loop
                try {
                    loop.body = expression?.expression(function, values) ?: statements?.let { braced ->
                        val built = braced.map { it.build(function, values) }
                        if (postTest) {
                            IrCompositeImpl(bracedStart, bracedEnd, builtIns.unitType, null, built)
                        } else {
                            IrBlockImpl(bracedStart, bracedEnd, builtIns.unitType, null, built)
                        }
                    }
                } finally {
                    loops.removeAt(loops.lastIndex)
                }
                if (postTest) loop.condition = condition.expression(function, values)
            }
            loop
        }
    }

    private fun DataInputStream.readThrow(start: Int, end: Int): Node {
        val value = readExpression()
        return Node { function, values ->
            IrThrowImpl(start, end, builtIns.nothingType, value.expression(function, values))
        }
    }

    private fun DataInputStream.readTry(start: Int, end: Int): Node {
        val type = readTypeNode()
        val tryResult = readExpression()
        val catches = readList {
            Catch(readInt(), readInt(), readVariable(IrDeclarationOrigin.CATCH_PARAMETER), readExpression())
        }
        val finallyExpression = readOptionalExpression()
        return Node { function, values ->
            val builtCatches: List<IrCatch> = catches.map { catch ->
                withScope(values) {
                    val parameter = catch.parameter(function, values)
                    val result = catch.result.expression(function, values)
                    IrCatchImpl(catch.start, catch.end, parameter, result, null)
                }
            }
            IrTryImpl(
                start,
                end,
                type(function),
                tryResult.expression(function, values),
                builtCatches,
                finallyExpression?.expression(function, values),
            )
        }
    }

    private class Catch(
        val start: Int,
        val end: Int,
        val parameter: (IrFunction, MutableList<IrValueDeclaration>) -> IrVariable,
        val result: Node,
    )

    private fun value(values: List<IrValueDeclaration>, id: Int): IrValueDeclaration =
        values.getOrNull(id) ?: throw Refused("value $id is not in scope")

    private fun built(build: (IrFunction?) -> IrExpression) = build

    private fun DataInputStream.readConstant(start: Int, end: Int): (IrFunction?) -> IrExpression = when (val tag = readByte().toInt()) {
        0 -> {
            val value = readBoolean()
            built { _ -> IrConstImpl.boolean(start, end, builtIns.booleanType, value) }
        }
        1 -> {
            val value = readInt()
            built { _ -> IrConstImpl.int(start, end, builtIns.intType, value) }
        }
        2 -> {
            val value = readLong()
            built { _ -> IrConstImpl.long(start, end, builtIns.longType, value) }
        }
        3 -> {
            val value = readString()
            built { _ -> IrConstImpl.string(start, end, builtIns.stringType, value) }
        }
        4 -> {
            val type = readTypeNode()
            built { function -> IrConstImpl.constNull(start, end, type(function)) }
        }
        5 -> {
            val value = readByte()
            built { _ -> IrConstImpl.byte(start, end, builtIns.byteType, value) }
        }
        6 -> {
            val value = readShort()
            built { _ -> IrConstImpl.short(start, end, builtIns.shortType, value) }
        }
        7 -> {
            val value = readUnsignedShort().toChar()
            built { _ -> IrConstImpl.char(start, end, builtIns.charType, value) }
        }
        8 -> {
            val value = Float.fromBits(readInt())
            built { _ -> IrConstImpl.float(start, end, builtIns.floatType, value) }
        }
        9 -> {
            val value = Double.fromBits(readLong())
            built { _ -> IrConstImpl.double(start, end, builtIns.doubleType, value) }
        }
        10 -> {
            val value = readByte()
            val type = unsignedType("UByte")
            built { _ -> IrConstImpl.byte(start, end, type, value) }
        }
        11 -> {
            val value = readShort()
            val type = unsignedType("UShort")
            built { _ -> IrConstImpl.short(start, end, type, value) }
        }
        12 -> {
            val value = readInt()
            val type = unsignedType("UInt")
            built { _ -> IrConstImpl.int(start, end, type, value) }
        }
        13 -> {
            val value = readLong()
            val type = unsignedType("ULong")
            built { _ -> IrConstImpl.long(start, end, type, value) }
        }
        else -> throw Refused("unknown constant kind $tag")
    }

    /** A read of an entry of an enum on the session's classpath. */
    private fun enumValue(start: Int, end: Int, name: ClassName, entry: String): IrExpression {
        val enum = ir.pluginContext.referenceClass(name.classId)
            ?: throw Refused("the enum $name names no class on the session's classpath")
        val symbol = enum.owner.declarations.filterIsInstance<IrEnumEntry>()
            .singleOrNull { it.name.asString() == entry }?.symbol
            ?: throw Refused("the enum $name has no entry $entry")
        return IrGetEnumValueImpl(start, end, enum.defaultType, symbol)
    }

    private fun DataInputStream.readCall(start: Int, end: Int, delegating: Boolean = false): Node {
        val callee: () -> IrFunctionSymbol = when (val tag = readByte().toInt()) {
            0 -> {
                val file = readInt()
                val index = readInt()
                ({
                    functions.getOrNull(file)?.getOrNull(index)?.symbol
                        ?: throw Refused("the module has no function $index in file $file")
                })
            }
            1 -> {
                val identity = readCallable()
                if (identity.kind == CallableKind.CONSTRUCTOR) {
                    ({ resolveConstructor(ir, identity, remappedClasses).symbol })
                } else {
                    ({ resolveFunction(ir, identity, remappedClasses, classesById).symbol })
                }
            }
            2 -> {
                val file = readInt()
                val classIdx = readInt()
                val index = readInt()
                val inheritedBy = if (readBoolean()) readInt() to readInt() else null
                ({
                    val declared = memberFunctions.getOrNull(file)?.getOrNull(classIdx)?.getOrNull(index)
                        ?: throw Refused("the module has no member function $index in class $classIdx in file $file")
                    if (inheritedBy == null) declared.symbol else inherited(declared, inheritedBy)
                })
            }
            3 -> {
                val file = readInt()
                val classIdx = if (readBoolean()) readInt() else null
                val index = readInt()
                val setter = readBoolean()
                val inheritedBy = if (readBoolean()) readInt() to readInt() else null
                ({
                    val property = property(file, classIdx, index)
                    val accessor = if (setter) property.setter else property.getter
                    if (accessor == null) throw Refused("the module's property ${property.name} has no setter")
                    if (inheritedBy == null) accessor.symbol else inherited(accessor, inheritedBy)
                })
            }
            4 -> {
                val file = readInt()
                val classIdx = readInt()
                val secondary = readInt()
                ({
                    val declared = if (secondary == 0) {
                        constructors.getOrNull(file)?.getOrNull(classIdx)
                    } else {
                        secondaryConstructors.getOrNull(file)?.getOrNull(classIdx)?.getOrNull(secondary - 1)
                    }
                    declared ?: throw Refused("the module has no constructor of class $classIdx in file $file")
                })
            }
            else -> throw Refused("unknown callee kind $tag")
        }
        val explicitOrigin = readCallOrigin()
        val type = readTypeNode()
        val typeArguments = readList { readTypeNode() }
        val arguments = readList { readOptionalExpression() }
        return Node { function, values ->
            val symbol = callee()
            val parameters = symbol.owner.parameters.size
            if (arguments.size != parameters) {
                throw Refused("a call to ${symbol.owner.name} passes ${arguments.size} arguments to its $parameters parameters")
            }
            // kotlinc's IR marks a property access, which the plugin IR spells as the call of its
            // getter or setter and cannot be written any other way: a read, or an assignment.
            val property = (symbol.owner as? IrSimpleFunction)?.correspondingPropertySymbol?.owner
            val origin = explicitOrigin ?: when {
                property == null -> null
                symbol.owner == property.getter -> IrStatementOrigin.GET_PROPERTY
                symbol.owner == property.setter -> IrStatementOrigin.EQ
                else -> null
            }
            val call = if (delegating) {
                val constructor = symbol as? IrConstructorSymbol
                    ?: throw Refused("a constructor delegation to ${symbol.owner.name}")
                IrDelegatingConstructorCallImpl(start, end, builtIns.unitType, constructor, typeArguments.size, origin)
            } else when (symbol) {
                is IrConstructorSymbol ->
                    IrConstructorCallImpl(start, end, type(function), symbol, typeArguments.size, 0, origin)
                is IrSimpleFunctionSymbol ->
                    IrCallImpl(start, end, type(function), symbol, typeArguments.size, origin, null)
                else -> throw Refused("a call of ${symbol.owner.name}")
            }
            typeArguments.forEachIndexed { index, argument -> call.typeArguments[index] = argument(function) }
            arguments.forEachIndexed { index, argument -> call.arguments[index] = argument?.expression(function, values) }
            call
        }
    }

    /** An annotation: the call of its class's one constructor with the arguments it names. */
    private fun DataInputStream.readAnnotation(start: Int, end: Int): () -> IrAnnotation {
        val name = readClassName()
        val arguments = readList { readString() to readAnnotationValue() }
        return {
            val annotationClass = ir.pluginContext.referenceClass(name.classId)
                ?: throw Refused("the annotation $name names no class on the session's classpath")
            val symbol = annotationClass.owner.constructors.singleOrNull()?.symbol
                ?: throw Refused("the annotation $name does not have one constructor")
            val call = IrAnnotationImpl.fromSymbolOwner(start, end, annotationClass.defaultType, symbol, null)
            for ((parameter, value) in arguments) {
                val index = symbol.owner.parameters.indexOfFirst { it.name.asString() == parameter }
                if (index < 0) throw Refused("the annotation $name has no parameter $parameter")
                val declared = symbol.owner.parameters[index]
                call.arguments[index] = value(declared.type, declared.varargElementType)
            }
            call
        }
    }

    /**
     * An annotation argument, built once the parameter or array that takes it gives its type, and
     * its element type when it is a vararg.
     */
    private fun DataInputStream.readAnnotationValue(): (IrType, IrType?) -> IrExpression {
        val start = readInt()
        val end = readInt()
        return when (val kind = readByte().toInt()) {
            0 -> {
                val constant = readConstant(start, end)
                return { _, _ -> constant(null) }
            }
            1 -> {
                val named = readTypeNode()
                return { _, _ ->
                    val type = named(null)
                    val classifier = type.classOrNull ?: throw Refused("a class literal of ${type.render()}")
                    IrClassReferenceImpl(start, end, builtIns.kClassClass.typeWith(type), classifier, type)
                }
            }
            2 -> {
                val name = readClassName()
                val entry = readString()
                return { _, _ ->
                    enumValue(start, end, name, entry)
                }
            }
            3 -> {
                val annotation = readAnnotation(start, end)
                return { _, _ -> annotation() }
            }
            4 -> {
                val elements = readList { readAnnotationValue() }
                return { type, varargElement ->
                    val element = varargElement ?: type.getArrayElementType(builtIns)
                    IrVarargImpl(start, end, type, element, elements.map { it(element, null) })
                }
            }
            else -> throw Refused("an annotation argument of kind $kind")
        }
    }

    private fun DataInputStream.readCallOrigin(): IrStatementOrigin? = when (val tag = readByte().toInt()) {
        0 -> null
        1 -> IrStatementOrigin.EQEQ
        2 -> IrStatementOrigin.EXCLEQ
        3 -> IrStatementOrigin.EQEQEQ
        4 -> IrStatementOrigin.EXCLEQEQ
        5 -> IrStatementOrigin.LT
        6 -> IrStatementOrigin.LTEQ
        7 -> IrStatementOrigin.GT
        8 -> IrStatementOrigin.GTEQ
        9 -> IrStatementOrigin.GET_PROPERTY
        10 -> IrStatementOrigin.PLUS
        11 -> IrStatementOrigin.MINUS
        12 -> IrStatementOrigin.MUL
        13 -> IrStatementOrigin.DIV
        14 -> IrStatementOrigin.PERC
        15 -> IrStatementOrigin.IN
        16 -> IrStatementOrigin.NOT_IN
        17 -> IrStatementOrigin.RANGE
        18 -> IrStatementOrigin.RANGE_UNTIL
        else -> updateOrigin(tag - 18)
    }

    private fun updateOrigin(tag: Int): IrStatementOrigin =
        UPDATE_ORIGINS.getOrNull(tag - 1) ?: throw Refused("unknown update origin $tag")

    /** The module's [index]th property of the [file]th file, or of its [classIdx]th class. */
    private fun property(file: Int, classIdx: Int?, index: Int): IrProperty {
        val declared = if (classIdx == null) {
            properties.getOrNull(file)
        } else {
            memberProperties.getOrNull(file)?.getOrNull(classIdx)
        }
        return declared?.getOrNull(index) ?: throw Refused("the module has no property $index in file $file")
    }

    /** A type read before the function whose type parameters it may name is known. */
    private fun DataInputStream.readTypeNode(): (IrFunction?) -> IrType {
        val identity = readType()
        return { function -> irType(identity, function) }
    }

    private fun resolveClassSymbol(className: ClassName): IrClassSymbol =
        classesById[className.classId]
            ?: resolveClass(className.classId) { "$className" }

    private fun unsignedType(name: String): IrType {
        val requested = ClassId(FqName("kotlin"), Name.identifier(name))
        return resolveClass(requested) { "kotlin.$name" }.owner.defaultType
    }

    private fun resolveClass(requested: ClassId, describe: () -> String): IrClassSymbol {
        val symbol = ir.pluginContext.referenceClass(requested)
            ?: throw Refused("${describe()} names no class on the session's classpath")
        recordRemappedClass(remappedClasses, requested, symbol.owner.classId)
        return symbol
    }

    private fun irType(identity: TypeIdentity, function: IrFunction?): IrType {
        val annotations = identity.annotations.map(::flexibilityAnnotation)
        val type = when (identity) {
            is ClassType -> {
                val symbol = resolveClassSymbol(identity.classifier)
                symbol.createType(identity.nullable, identity.arguments.map { irArgument(it, function) })
            }
            is TypeParameterType -> throw Refused(
                "the plugin host cannot build a module function's type parameters yet",
            )
        }
        return if (annotations.isEmpty()) type else type.addAnnotations(annotations)
    }

    /** The annotation fir2ir marks a flexible type with; no other type annotation is built yet. */
    private fun flexibilityAnnotation(name: ClassName): IrAnnotation {
        val provider = ir.components.specialAnnotationsProvider
        val annotation = when (name.classId.asString()) {
            "kotlin/internal/ir/FlexibleNullability" -> provider?.generateFlexibleNullabilityAnnotation()
            "kotlin/internal/ir/FlexibleMutability" -> provider?.generateFlexibleMutabilityAnnotation()
            else -> null
        }
        return annotation ?: throw Refused("the plugin host cannot build the type annotation $name yet")
    }

    private fun irArgument(identity: ArgumentIdentity, function: IrFunction?): IrTypeArgument = when (identity) {
        Star -> IrStarProjectionImpl
        is Projection -> makeTypeProjection(irType(identity.type, function), identity.variance)
    }
}
