package krusty.pluginhost

import java.io.DataOutputStream
import org.jetbrains.kotlin.descriptors.ClassKind
import org.jetbrains.kotlin.descriptors.DescriptorVisibilities
import org.jetbrains.kotlin.descriptors.DescriptorVisibility
import org.jetbrains.kotlin.descriptors.Modality
import org.jetbrains.kotlin.ir.IrElement
import org.jetbrains.kotlin.ir.IrStatement
import org.jetbrains.kotlin.ir.declarations.IrAnonymousInitializer
import org.jetbrains.kotlin.ir.declarations.IrClass
import org.jetbrains.kotlin.ir.declarations.IrDeclaration
import org.jetbrains.kotlin.ir.declarations.IrConstructor
import org.jetbrains.kotlin.ir.declarations.IrDeclarationOrigin
import org.jetbrains.kotlin.ir.declarations.IrDeclarationParent
import org.jetbrains.kotlin.ir.declarations.IrField
import org.jetbrains.kotlin.ir.declarations.IrFile
import org.jetbrains.kotlin.ir.declarations.IrFunction
import org.jetbrains.kotlin.ir.declarations.IrPackageFragment
import org.jetbrains.kotlin.ir.declarations.IrParameterKind
import org.jetbrains.kotlin.ir.declarations.IrProperty
import org.jetbrains.kotlin.ir.declarations.IrSimpleFunction
import org.jetbrains.kotlin.ir.declarations.IrValueDeclaration
import org.jetbrains.kotlin.ir.declarations.IrVariable
import org.jetbrains.kotlin.ir.expressions.IrBlock
import org.jetbrains.kotlin.ir.expressions.IrBlockBody
import org.jetbrains.kotlin.ir.expressions.IrCall
import org.jetbrains.kotlin.ir.expressions.IrVararg
import org.jetbrains.kotlin.ir.expressions.IrGetEnumValue
import org.jetbrains.kotlin.ir.expressions.IrClassReference
import org.jetbrains.kotlin.ir.expressions.IrConst
import org.jetbrains.kotlin.ir.expressions.IrConstKind
import org.jetbrains.kotlin.ir.expressions.IrConstructorCall
import org.jetbrains.kotlin.ir.expressions.IrDelegatingConstructorCall
import org.jetbrains.kotlin.ir.expressions.IrFunctionAccessExpression
import org.jetbrains.kotlin.ir.expressions.IrExpression
import org.jetbrains.kotlin.ir.expressions.IrFunctionExpression
import org.jetbrains.kotlin.ir.expressions.IrGetField
import org.jetbrains.kotlin.ir.expressions.IrGetObjectValue
import org.jetbrains.kotlin.ir.expressions.IrGetValue
import org.jetbrains.kotlin.ir.expressions.IrInstanceInitializerCall
import org.jetbrains.kotlin.ir.expressions.IrReturn
import org.jetbrains.kotlin.ir.expressions.IrSetField
import org.jetbrains.kotlin.ir.expressions.IrSetValue
import org.jetbrains.kotlin.ir.expressions.IrStatementOrigin
import org.jetbrains.kotlin.ir.expressions.IrTypeOperator
import org.jetbrains.kotlin.ir.expressions.IrTypeOperatorCall
import org.jetbrains.kotlin.ir.expressions.IrStringConcatenation
import org.jetbrains.kotlin.ir.expressions.IrThrow
import org.jetbrains.kotlin.ir.expressions.IrTry
import org.jetbrains.kotlin.ir.expressions.IrWhen
import org.jetbrains.kotlin.ir.symbols.IrClassSymbol
import org.jetbrains.kotlin.ir.symbols.IrTypeParameterSymbol
import org.jetbrains.kotlin.ir.types.IrSimpleType
import org.jetbrains.kotlin.ir.types.IrStarProjection
import org.jetbrains.kotlin.ir.types.IrType
import org.jetbrains.kotlin.ir.types.IrTypeArgument
import org.jetbrains.kotlin.ir.types.IrTypeProjection
import org.jetbrains.kotlin.ir.types.SimpleTypeNullability
import org.jetbrains.kotlin.ir.types.classFqName
import org.jetbrains.kotlin.ir.types.isMarkedNullable
import org.jetbrains.kotlin.ir.types.isUnit
import org.jetbrains.kotlin.ir.util.parentAsClass
import org.jetbrains.kotlin.ir.util.classId
import org.jetbrains.kotlin.ir.util.parentClassOrNull
import org.jetbrains.kotlin.ir.util.render
import org.jetbrains.kotlin.ir.expressions.IrBreak
import org.jetbrains.kotlin.ir.expressions.IrBreakContinue
import org.jetbrains.kotlin.ir.expressions.IrComposite
import org.jetbrains.kotlin.ir.expressions.IrContainerExpression
import org.jetbrains.kotlin.ir.expressions.IrContinue
import org.jetbrains.kotlin.ir.expressions.IrDoWhileLoop
import org.jetbrains.kotlin.ir.expressions.IrLoop
import org.jetbrains.kotlin.ir.expressions.IrWhileLoop
import org.jetbrains.kotlin.name.ClassId
import org.jetbrains.kotlin.types.Variance

/** A class to write, with the index of its enclosing class among its file's. */
private class OutputClass(val irClass: IrClass, val outer: Int?, val memberFunctions: List<IrSimpleFunction>)

/**
 * Writes the module the loaded plugins left, in the framing [ModuleBuilder] reads
 * (`crates/krusty-plugin-host/src/protocol/module_ir.rs` reads it back): the files krusty sent, in
 * its order, each with every declaration it holds now. An element a plugin made without a source
 * position keeps kotlinc's offsets for that, `UNDEFINED_OFFSET` or `SYNTHETIC_OFFSET`.
 *
 * The whole module is written before anything is sent, so IR outside what krusty's plugin IR covers
 * refuses the request by what it is, instead of returning a module with that IR left out.
 */
internal class ModuleWriter(
    /** Each file krusty sent, in its order, with its text. */
    private val sent: Map<IrFile, String>,
    private val remappedClasses: Map<ClassId, ClassId> = emptyMap(),
) {
    private fun outputClassId(raw: ClassId): ClassId = remappedClasses[raw] ?: raw

    private sealed interface ModuleCallee {
        class TopLevel(val file: Int, val function: Int) : ModuleCallee
        class Member(val file: Int, val classIndex: Int, val function: Int) : ModuleCallee
        /** [secondary] is the position among the class's secondary constructors; null for the primary one. */
        class Constructor(val file: Int, val classIndex: Int, val secondary: Int?) : ModuleCallee
        class Accessor(val file: Int, val classIndex: Int?, val property: Int, val setter: Boolean) : ModuleCallee
    }

    /** Each function of the module as it is now, by its file (and class) and position. */
    private val functions = HashMap<IrSimpleFunction, ModuleCallee>()
    private val constructors = HashMap<IrConstructor, ModuleCallee.Constructor>()
    private val classPositions = HashMap<IrDeclarationParent, Pair<Int, Int>>()
    private val fileTopLevelFunctions = HashMap<IrFile, List<IrSimpleFunction>>()
    private val fileClasses = HashMap<IrFile, List<OutputClass>>()
    private val fileProperties = HashMap<IrFile, List<IrProperty>>()
    private val classProperties = HashMap<IrClass, List<IrProperty>>()
    private val primaryConstructors = HashMap<IrClass, IrConstructor>()
    private val secondaryConstructors = HashMap<IrClass, List<IrConstructor>>()
    /** The loops being written, outermost first, which a jump names by its depth among them. */
    private val loops = ArrayList<IrLoop>()
    private val initializerBlocks = HashMap<IrClass, List<IrAnonymousInitializer>>()

    fun write(files: List<IrFile>): ByteArray {
        val added = files.filter { it !in sent }
        if (added.isNotEmpty()) {
            throw Refused("a plugin added the file ${added.first().fileEntry.name}, which krusty's plugin IR does not cover yet")
        }
        val missing = sent.keys.filter { it !in files }
        if (missing.isNotEmpty()) throw Refused("a plugin removed the file ${missing.first().fileEntry.name}")
        files.forEachIndexed { fileIndex, file ->
            val topFunctions = mutableListOf<IrSimpleFunction>()
            val classes = mutableListOf<OutputClass>()
            val properties = mutableListOf<IrProperty>()
            for (declaration in file.declarations) {
                when (declaration) {
                    is IrSimpleFunction -> {
                        functions[declaration] = ModuleCallee.TopLevel(fileIndex, topFunctions.size)
                        topFunctions += declaration
                    }
                    is IrClass -> numberClass(fileIndex, classes, declaration, outer = null)
                    is IrProperty -> {
                        numberAccessors(fileIndex, null, properties.size, declaration)
                        properties += declaration
                    }
                    else -> throw uncovered(declaration, "a top-level declaration other than a function, property or class")
                }
            }
            fileTopLevelFunctions[file] = topFunctions
            fileClasses[file] = classes
            fileProperties[file] = properties
        }
        val bytes = java.io.ByteArrayOutputStream()
        DataOutputStream(bytes).apply {
            writeInt(files.size)
            for (file in files) writeFile(file)
        }.flush()
        return bytes.toByteArray()
    }

    /** Numbers [irClass]'s members, then the classes nested in it: the file's classes in pre-order. */
    private fun numberClass(file: Int, classes: MutableList<OutputClass>, irClass: IrClass, outer: Int?) {
        val memberFunctions = classFunctions(irClass)
        val classIndex = classes.size
        classes += OutputClass(irClass, outer, memberFunctions)
        classPositions[irClass] = file to classIndex
        memberFunctions.forEachIndexed { fnIndex, fn ->
            functions[fn] = ModuleCallee.Member(file, classIndex, fnIndex)
        }
        primaryConstructors[irClass]?.let { constructors[it] = ModuleCallee.Constructor(file, classIndex, null) }
        secondaryConstructors.getValue(irClass).forEachIndexed { index, constructor ->
            constructors[constructor] = ModuleCallee.Constructor(file, classIndex, index)
        }
        classProperties.getValue(irClass).forEachIndexed { index, property ->
            numberAccessors(file, classIndex, index, property)
        }
        for (nested in irClass.declarations.filterIsInstance<IrClass>()) {
            numberClass(file, classes, nested, classIndex)
        }
    }

    private fun numberAccessors(file: Int, classIndex: Int?, index: Int, property: IrProperty) {
        property.getter?.let { functions[it] = ModuleCallee.Accessor(file, classIndex, index, setter = false) }
        property.setter?.let { functions[it] = ModuleCallee.Accessor(file, classIndex, index, setter = true) }
    }

    private fun classFunctions(irClass: IrClass): List<IrSimpleFunction> {
        if (irClass.typeParameters.isNotEmpty()) throw uncovered(irClass, "a class with type parameters")
        val flags = listOfNotNull(
            "data".takeIf { irClass.isData },
            "inner".takeIf { irClass.isInner },
            "value".takeIf { irClass.isValue },
            "expect".takeIf { irClass.isExpect },
            "external".takeIf { irClass.isExternal },
            "fun".takeIf { irClass.isFun && irClass.kind != ClassKind.INTERFACE },
        )
        if (flags.isNotEmpty()) throw uncovered(irClass, "a class with the ${flags.joinToString(" ")} modifier")
        val memberFunctions = mutableListOf<IrSimpleFunction>()
        val properties = mutableListOf<IrProperty>()
        classProperties[irClass] = properties
        val secondaries = mutableListOf<IrConstructor>()
        secondaryConstructors[irClass] = secondaries
        val blocks = mutableListOf<IrAnonymousInitializer>()
        initializerBlocks[irClass] = blocks
        for (declaration in irClass.declarations) {
            when (declaration) {
                is IrSimpleFunction -> {
                    if (!declaration.isFakeOverride) {
                        memberFunctions += declaration
                    }
                }
                is IrConstructor -> {
                    checkConstructor(irClass, declaration)
                    if (!declaration.isPrimary) {
                        secondaries += declaration
                    } else {
                        if (primaryConstructors.put(irClass, declaration) != null) {
                            throw uncovered(declaration, "a second primary constructor")
                        }
                        checkPrimaryConstructor(irClass, declaration)
                    }
                }
                is IrProperty -> if (!declaration.isFakeOverride) properties += declaration
                is IrClass -> Unit // Numbered as a class of its own.
                is IrAnonymousInitializer -> blocks += declaration
                else -> throw uncovered(declaration, "a class member other than a function, property or class")
            }
        }
        return memberFunctions
    }

    private fun checkConstructor(irClass: IrClass, constructor: IrConstructor) {
        if (irClass.kind != ClassKind.CLASS && irClass.kind != ClassKind.OBJECT) {
            throw uncovered(constructor, "a constructor of a ${irClass.kind}")
        }
        if (constructor.typeParameters.isNotEmpty()) throw uncovered(constructor, "a constructor with type parameters")
        if (constructor.parameters.any { it.kind != IrParameterKind.Regular }) {
            throw uncovered(constructor, "a constructor with a receiver")
        }
    }

    /** Its body is not sent, so it must be the one [ModuleBuilder] gives a primary constructor. */
    private fun checkPrimaryConstructor(irClass: IrClass, constructor: IrConstructor) {
        val statements = (constructor.body as? IrBlockBody)?.statements
        val delegating = statements?.getOrNull(0) as? IrDelegatingConstructorCall
        val initializer = statements?.getOrNull(1) as? IrInstanceInitializerCall
        if (statements?.size != 2 ||
            delegating?.symbol?.owner?.parentClassOrNull?.classId?.asFqNameString() != "kotlin.Any" ||
            initializer?.classSymbol != irClass.symbol
        ) {
            throw uncovered(constructor, "a constructor body other than the default one")
        }
    }

    private fun DataOutputStream.writeFile(file: IrFile) {
        writeString(file.fileEntry.name)
        writeString(file.packageFqName.asString())
        writeString(sent.getValue(file))
        val topFunctions = fileTopLevelFunctions.getValue(file)
        writeInt(topFunctions.size)
        for (declaration in topFunctions) writeFunction(declaration, ownerClass = null)
        val properties = fileProperties.getValue(file)
        writeInt(properties.size)
        for (property in properties) writeProperty(property, ownerClass = null)
        val classes = fileClasses.getValue(file)
        writeInt(classes.size)
        for (output in classes) writeClass(output)
    }

    private fun DataOutputStream.writeModality(element: IrDeclaration, modality: Modality) {
        writeByte(
            when (modality) {
                Modality.FINAL -> 0
                Modality.OPEN -> 1
                Modality.ABSTRACT -> 2
                else -> throw uncovered(element, "a $modality declaration")
            },
        )
    }

    private fun DataOutputStream.writeClass(output: OutputClass) {
        val irClass = output.irClass
        val memberFunctions = output.memberFunctions
        writeOffsets(irClass)
        writeString(irClass.name.asString())
        writeInt(output.outer ?: -1)
        writeBoolean(irClass.isCompanion)
        writeByte(
            when (irClass.kind) {
                ClassKind.CLASS -> 0
                ClassKind.INTERFACE -> if (irClass.isFun) 3 else 1
                ClassKind.OBJECT -> 2
                else -> throw uncovered(irClass, "a ${irClass.kind} class")
            },
        )
        writeVisibility(irClass, irClass.visibility)
        writeModality(irClass, irClass.modality)
        writeInt(irClass.superTypes.size)
        for (superType in irClass.superTypes) writeType(superType, null)
        writeAnnotations(irClass.annotations)
        val constructor = primaryConstructors[irClass]
        writeBoolean(constructor != null)
        if (constructor != null) {
            writeOffsets(constructor)
            writeVisibility(constructor, constructor.visibility)
            writeParameters(constructor)
            writeAnnotations(constructor.annotations)
        }
        val secondaries = secondaryConstructors.getValue(irClass)
        writeInt(secondaries.size)
        for (secondary in secondaries) writeSecondaryConstructor(irClass, secondary)
        val blocks = initializerBlocks.getValue(irClass)
        writeInt(blocks.size)
        for (block in blocks) writeInitializerBlock(irClass, block)
        writeInt(memberFunctions.size)
        for (function in memberFunctions) writeFunction(function, ownerClass = irClass)
        val properties = classProperties.getValue(irClass)
        writeInt(properties.size)
        for (property in properties) writeProperty(property, ownerClass = irClass)
    }

    private fun DataOutputStream.writeSecondaryConstructor(irClass: IrClass, constructor: IrConstructor) {
        writeOffsets(constructor)
        writeVisibility(constructor, constructor.visibility)
        writeParameters(constructor)
        writeAnnotations(constructor.annotations)
        val body = constructor.body as? IrBlockBody
            ?: throw uncovered(constructor, "a constructor without a block body")
        val receiver = irClass.thisReceiver
            ?: throw uncovered(constructor, "a constructor of a class without a this receiver")
        val values = mutableListOf<IrValueDeclaration>(receiver)
        values += constructor.parameters
        writeBody(body, constructor, values)
    }

    private fun DataOutputStream.writeInitializerBlock(irClass: IrClass, block: IrAnonymousInitializer) {
        if (block.isStatic) throw uncovered(block, "a static initializer block")
        writeOffsets(block)
        // It reads what the primary constructor, which runs it, does.
        val constructor = primaryConstructors[irClass] ?: secondaryConstructors.getValue(irClass).first()
        val receiver = irClass.thisReceiver
            ?: throw uncovered(block, "an initializer block of a class without a this receiver")
        val values = mutableListOf<IrValueDeclaration>(receiver)
        primaryConstructors[irClass]?.let { values += it.parameters }
        writeBody(block.body, constructor, values)
    }

    private fun DataOutputStream.writeProperty(property: IrProperty, ownerClass: IrClass?) {
        val flags = listOfNotNull(
            "lateinit".takeIf { property.isLateinit },
            "delegated".takeIf { property.isDelegated },
            "external".takeIf { property.isExternal },
            "expect".takeIf { property.isExpect },
        )
        if (flags.isNotEmpty()) throw uncovered(property, "a ${flags.joinToString(" ")} property")
        val field = property.backingField
        if (field == null && property.modality != Modality.ABSTRACT) {
            throw uncovered(property, "a property without a backing field")
        }
        if (field != null &&
            (field.name != property.name ||
                field.origin != IrDeclarationOrigin.PROPERTY_BACKING_FIELD ||
                field.visibility != (if (property.isConst) property.visibility else DescriptorVisibilities.PRIVATE) ||
                field.isFinal == property.isVar ||
                field.isStatic != (ownerClass == null))
        ) {
            throw uncovered(field, "a backing field other than the default one")
        }
        for (accessor in listOfNotNull(property.getter, property.setter)) {
            if (accessor.origin != IrDeclarationOrigin.DEFAULT_PROPERTY_ACCESSOR ||
                accessor.visibility != property.visibility ||
                accessor.modality != property.modality ||
                accessor.isInline ||
                !hasDefaultBody(accessor, field, accessor === property.getter, ownerClass)
            ) {
                throw uncovered(accessor, "an accessor other than the default one")
            }
        }
        if (property.getter == null || (property.setter != null) != property.isVar) {
            throw uncovered(property, "a property without its default accessors")
        }
        val initializer = field?.initializer?.expression
        val getter = property.getter!!
        val setter = property.setter
        if (setter != null && (setter.startOffset != getter.startOffset || setter.endOffset != getter.endOffset)) {
            throw uncovered(setter, "a setter at another place than the getter")
        }
        writeOffsets(property)
        writeOffsets(getter)
        writeString(property.name.asString())
        writeVisibility(property, property.visibility)
        writeModality(property, property.modality)
        writeBoolean(property.isVar)
        writeBoolean(property.isConst)
        writeType(field?.type ?: getter.returnType, getter)
        val scope = mutableListOf<IrValueDeclaration>()
        if (ownerClass != null) {
            scope += ownerClass.thisReceiver ?: throw uncovered(ownerClass, "a class without a this receiver")
            primaryConstructors[ownerClass]?.let { scope += it.parameters }
        }
        writeOptionalExpression(initializer, getter, scope)
        writeAnnotations(property.annotations)
        writeAnnotations(field?.annotations.orEmpty())
        writeAnnotations(getter.annotations)
        writeAnnotations(setter?.annotations.orEmpty())
    }

    /**
     * Whether [accessor] has the parameters fir2ir gives a default accessor over [field] and does
     * nothing but read or write it: the body is not sent, so any other one would be lost.
     */
    private fun hasDefaultBody(
        accessor: IrSimpleFunction,
        field: IrField?,
        isGetter: Boolean,
        ownerClass: IrClass?,
    ): Boolean {
        val receivers = accessor.parameters.filter { it.kind == IrParameterKind.DispatchReceiver }
        val values = accessor.parameters.filter { it.kind == IrParameterKind.Regular }
        if (accessor.parameters.size != receivers.size + values.size) return false
        if (receivers.size != (if (ownerClass == null) 0 else 1)) return false
        if (accessor.typeParameters.isNotEmpty()) return false
        if (values.any { it.defaultValue != null || it.annotations.isNotEmpty() }) return false
        // An abstract property's accessors have no body.
        if (field == null) {
            val written = if (isGetter) 0 else 1
            return accessor.body == null && values.size == written
        }
        fun isReceiver(expression: IrExpression?) =
            if (ownerClass == null) expression == null
            else (expression as? IrGetValue)?.symbol == receivers.single().symbol
        val statement = (accessor.body as? IrBlockBody)?.statements?.singleOrNull() ?: return false
        if (isGetter) {
            if (values.isNotEmpty() || accessor.returnType != field.type) return false
            if (statement !is IrReturn || statement.returnTargetSymbol != accessor.symbol) return false
            val read = statement.value as? IrGetField ?: return false
            return read.symbol == field.symbol && read.superQualifierSymbol == null && isReceiver(read.receiver)
        }
        val value = values.singleOrNull() ?: return false
        if (value.type != field.type || !accessor.returnType.isUnit()) return false
        val write = statement as? IrSetField ?: return false
        return write.symbol == field.symbol &&
            write.superQualifierSymbol == null &&
            isReceiver(write.receiver) &&
            (write.value as? IrGetValue)?.symbol == value.symbol
    }

    private fun DataOutputStream.writeVisibility(at: IrElement, visibility: DescriptorVisibility) {
        writeByte(
            when (visibility) {
                DescriptorVisibilities.PUBLIC -> 0
                DescriptorVisibilities.INTERNAL -> 1
                DescriptorVisibilities.PRIVATE -> 2
                DescriptorVisibilities.PROTECTED -> 3
                else -> throw uncovered(at, "a declaration with $visibility visibility")
            },
        )
    }

    private fun DataOutputStream.writeFunction(function: IrSimpleFunction, ownerClass: IrClass?) {
        writeOffsets(function)
        writeString(function.name.asString())
        writeVisibility(function, function.visibility)
        writeModality(function, function.modality)
        writeBoolean(function.isOperator)
        writeBoolean(function.isInfix)
        val generated = function.origin as? IrDeclarationOrigin.GeneratedByPlugin
        writeBoolean(generated != null)
        if (generated != null) {
            val key = generated.pluginKey ?: throw uncovered(function, "a generated function without a key")
            writeString(DeclarationKeys.token(key))
        }
        if (function.typeParameters.isNotEmpty()) throw uncovered(function, "a function with type parameters")
        // What a member overrides follows from its class's supertypes and is not sent.
        if (ownerClass == null && function.overriddenSymbols.isNotEmpty()) {
            throw uncovered(function, "an overriding function")
        }
        checkFunctionShape(function, ownerClass)
        val regular = writeParameters(function)
        writeType(function.returnType, function)
        writeAnnotations(function.annotations)
        val body = function.body
        writeBoolean(body != null)
        if (body == null) {
            if (function.modality != Modality.ABSTRACT) throw uncovered(function, "a function without a body")
            return
        }
        if (function.modality == Modality.ABSTRACT) throw uncovered(function, "an abstract function with a body")
        if (body !is IrBlockBody) throw uncovered(function, "a function without a block body")
        val values = function.parameters.toMutableList<IrValueDeclaration>()
        if (ownerClass == null && values.size != regular) {
            throw uncovered(function, "a function with non-regular parameters")
        }
        writeBody(body, function, values)
    }

    private fun checkFunctionShape(function: IrSimpleFunction, ownerClass: IrClass?) {
        if (ownerClass != null) {
            val dispatch = function.parameters.firstOrNull()
            if (dispatch == null || dispatch.kind != IrParameterKind.DispatchReceiver) {
                throw uncovered(function, "a member function without a dispatch receiver parameter")
            }
            val other = function.parameters.drop(1).firstOrNull { it.kind != IrParameterKind.Regular }
            if (other != null) throw uncovered(function, "a function with a ${other.kind} parameter")
        } else {
            if (function.modality != Modality.FINAL) {
                throw uncovered(function, "a ${function.modality} function")
            }
            val other = function.parameters.firstOrNull { it.kind != IrParameterKind.Regular }
            if (other != null) throw uncovered(function, "a function with a ${other.kind} parameter")
        }
        val modifiers = listOfNotNull(
            "inline".takeIf { function.isInline },
            "suspend".takeIf { function.isSuspend },
            "tailrec".takeIf { function.isTailrec },
            "external".takeIf { function.isExternal },
            "expect".takeIf { function.isExpect },
        )
        if (modifiers.isNotEmpty()) throw uncovered(function, "a function with the ${modifiers.joinToString(" ")} modifier")
    }

    private fun DataOutputStream.writeParameters(function: IrFunction): Int {
        val regular = function.parameters.filter { it.kind == IrParameterKind.Regular }
        writeInt(regular.size)
        // A default value reads what the body does: the class's `this` or the dispatch receiver,
        // then the parameters.
        val values = mutableListOf<IrValueDeclaration>()
        if (function is IrConstructor) {
            values += function.parentAsClass.thisReceiver
                ?: throw uncovered(function, "a constructor of a class without a this receiver")
        }
        values += function.parameters
        for (parameter in regular) {
            if (parameter.varargElementType != null) throw uncovered(parameter, "a vararg parameter")
            if (parameter.isCrossinline || parameter.isNoinline) {
                throw uncovered(parameter, "a crossinline or noinline parameter")
            }
            writeOffsets(parameter)
            writeString(parameter.name.asString())
            writeType(parameter.type, function)
            writeAnnotations(parameter.annotations)
            writeOptionalExpression(parameter.defaultValue?.expression, function, values)
        }
        return regular.size
    }

    private fun DataOutputStream.writeBody(
        body: IrBlockBody,
        function: IrFunction,
        values: MutableList<IrValueDeclaration>,
    ) {
        writeOffsets(body)
        writeStatements(body.statements, function, values)
    }

    private fun DataOutputStream.writeStatements(
        statements: List<IrStatement>,
        function: IrFunction,
        values: MutableList<IrValueDeclaration>,
    ) {
        writeInt(statements.size)
        for (statement in statements) {
            when (statement) {
                is IrVariable -> {
                    writeByte(0)
                    writeVariable(statement, function, values)
                }
                is IrExpression -> {
                    writeByte(1)
                    writeExpression(statement, function, values)
                }
                else -> throw uncovered(statement, "a statement")
            }
        }
    }

    private fun DataOutputStream.writeLoop(
        loop: IrLoop,
        function: IrFunction,
        values: MutableList<IrValueDeclaration>,
        postTest: Boolean,
    ) {
        writeByte(19)
        writeBoolean(postTest)
        val label = loop.label
        writeBoolean(label != null)
        if (label != null) writeString(label)
        // A `do`-`while`'s condition sees what its body declares.
        withScope(values) {
            if (!postTest) writeExpression(loop.condition, function, values)
            loops += loop
            try {
                val body = loop.body
                val braced = if (postTest) body is IrComposite else body is IrBlock
                when {
                    body == null -> writeByte(0)
                    braced -> {
                        writeByte(2)
                        writeOffsets(body)
                        val statements = (body as IrContainerExpression).statements
                        writeStatements(statements, function, values)
                    }
                    else -> {
                        writeByte(1)
                        writeExpression(body, function, values)
                    }
                }
            } finally {
                loops.removeAt(loops.lastIndex)
            }
            if (postTest) writeExpression(loop.condition, function, values)
        }
    }

    private fun DataOutputStream.writeJump(tag: Int, jump: IrBreakContinue, function: IrFunction) {
        val depth = loops.asReversed().indexOfFirst { it === jump.loop }
        if (depth < 0) throw uncovered(function, "a jump out of a loop of another function")
        writeByte(tag)
        writeInt(depth)
    }

    private inline fun withScope(values: MutableList<IrValueDeclaration>, block: () -> Unit) {
        val mark = values.size
        try {
            block()
        } finally {
            while (values.size > mark) values.removeAt(values.lastIndex)
        }
    }

    private fun DataOutputStream.writeVariable(
        variable: IrVariable,
        function: IrFunction,
        values: MutableList<IrValueDeclaration>,
    ) {
        if (variable.isConst || variable.isLateinit) throw uncovered(variable, "a const or lateinit variable")
        if (variable.annotations.isNotEmpty()) throw uncovered(variable, "an annotated variable")
        writeOffsets(variable)
        writeString(variable.name.asString())
        writeType(variable.type, function)
        writeBoolean(variable.isVar)
        writeBoolean(variable.origin == IrDeclarationOrigin.IR_TEMPORARY_VARIABLE)
        writeOptionalExpression(variable.initializer, function, values)
        values += variable
    }

    private fun DataOutputStream.writeOptionalExpression(
        expression: IrExpression?,
        function: IrFunction,
        values: MutableList<IrValueDeclaration>,
    ) {
        if (expression == null) {
            writeBoolean(false)
        } else {
            writeBoolean(true)
            writeExpression(expression, function, values)
        }
    }

    private fun DataOutputStream.writeExpression(
        expression: IrExpression,
        function: IrFunction,
        values: MutableList<IrValueDeclaration>,
    ) {
        writeOffsets(expression)
        when (expression) {
            is IrConst -> {
                writeByte(0)
                writeConstant(expression, function)
            }
            is IrGetValue -> {
                val tag = when (expression.origin) {
                    null -> 1
                    IrStatementOrigin.IMPLICIT_ARGUMENT -> 12
                    IrStatementOrigin.INITIALIZE_PROPERTY_FROM_PARAMETER -> 13
                    in UPDATE_ORIGINS -> 22
                    else -> throw uncovered(expression, "a value read with origin ${expression.origin}")
                }
                writeByte(tag)
                writeInt(valueId(expression, expression.symbol.owner, values))
                if (tag == 22) writeByte(updateOriginTag(expression.origin))
            }
            is IrSetValue -> {
                writeByte(2)
                writeInt(valueId(expression, expression.symbol.owner, values))
                writeByte(updateOriginTag(expression.origin))
                writeExpression(expression.value, function, values)
            }
            is IrSetField -> {
                val property = expression.symbol.owner.correspondingPropertySymbol?.owner
                val position = property?.getter?.let { functions[it] } as? ModuleCallee.Accessor
                val qualifier = expression.superQualifierSymbol?.owner
                if (position == null || qualifier != null && qualifier != expression.symbol.owner.parent) {
                    throw uncovered(expression, "a write to a field that is not the module's own")
                }
                writeByte(18)
                writeInt(position.file)
                writeBoolean(position.classIndex != null)
                position.classIndex?.let { writeInt(it) }
                writeInt(position.property)
                val receiver = expression.receiver
                writeBoolean(receiver != null)
                if (receiver != null) writeExpression(receiver, function, values)
                writeExpression(expression.value, function, values)
                writeBoolean(qualifier != null)
            }
            is IrReturn -> {
                if (expression.returnTargetSymbol != function.symbol) {
                    throw uncovered(expression, "a return from a declaration other than its function")
                }
                writeByte(3)
                writeExpression(expression.value, function, values)
            }
            is IrCall -> {
                writeByte(4)
                writeCall(expression, function, values)
            }
            is IrConstructorCall -> {
                writeByte(4)
                writeConstructorCall(expression, function, values)
            }
            is IrDelegatingConstructorCall -> {
                writeByte(15)
                writeConstructorCall(expression, function, values)
            }
            is IrInstanceInitializerCall -> {
                if (expression.classSymbol != (function as? IrConstructor)?.parent.let { (it as? IrClass)?.symbol }) {
                    throw uncovered(expression, "the initializers of another class")
                }
                writeByte(16)
            }
            is IrBlock -> {
                writeByte(5)
                writeType(expression.type, function)
                // krusty lowers a block the same whatever its origin, so an origin a plugin chose
                // for its own blocks is not sent back.
                writeByte(
                    when (val origin = expression.origin) {
                        IrStatementOrigin.WHEN -> 1
                        in UPDATE_ORIGINS -> 1 + updateOriginTag(origin)
                        else -> 0
                    },
                )
                withScope(values) {
                    writeStatements(expression.statements, function, values)
                }
            }
            is IrStringConcatenation -> {
                writeByte(6)
                writeInt(expression.arguments.size)
                for (argument in expression.arguments) writeExpression(argument, function, values)
            }
            is IrFunctionExpression -> {
                if (expression.origin != IrStatementOrigin.LAMBDA) {
                    throw uncovered(expression, "a function expression with origin ${expression.origin}")
                }
                val lambda = expression.function
                if (lambda.typeParameters.isNotEmpty()) throw uncovered(lambda, "a generic lambda")
                if (lambda.annotations.isNotEmpty()) throw uncovered(lambda, "an annotated lambda")
                checkFunctionShape(lambda, null)
                if (lambda.isOperator || lambda.isInfix) throw uncovered(lambda, "an operator or infix lambda")
                val lambdaBody = lambda.body as? IrBlockBody
                    ?: throw uncovered(lambda, "a lambda without a block body")
                writeByte(7)
                writeType(expression.type, function)
                writeOffsets(lambda)
                writeParameters(lambda)
                writeType(lambda.returnType, lambda)
                withScope(values) {
                    values += lambda.parameters
                    writeBody(lambdaBody, lambda, values)
                }
            }
            is IrWhen -> {
                writeByte(8)
                writeType(expression.type, function)
                writeByte(whenOriginTag(expression, expression.origin))
                writeInt(expression.branches.size)
                for (branch in expression.branches) {
                    writeOffsets(branch)
                    writeExpression(branch.condition, function, values)
                    writeExpression(branch.result, function, values)
                }
            }
            is IrWhileLoop -> writeLoop(expression, function, values, postTest = false)
            is IrDoWhileLoop -> writeLoop(expression, function, values, postTest = true)
            is IrBreak -> writeJump(20, expression, function)
            is IrContinue -> writeJump(21, expression, function)
            is IrThrow -> {
                writeByte(9)
                writeExpression(expression.value, function, values)
            }
            is IrTry -> {
                writeByte(10)
                writeType(expression.type, function)
                writeExpression(expression.tryResult, function, values)
                writeInt(expression.catches.size)
                for (catch in expression.catches) {
                    writeOffsets(catch)
                    withScope(values) {
                        writeVariable(catch.catchParameter, function, values)
                        writeExpression(catch.result, function, values)
                    }
                }
                writeOptionalExpression(expression.finallyExpression, function, values)
            }
            is IrTypeOperatorCall -> {
                writeByte(14)
                writeByte(
                    when (expression.operator) {
                        IrTypeOperator.INSTANCEOF -> 0
                        IrTypeOperator.NOT_INSTANCEOF -> 1
                        IrTypeOperator.CAST -> 2
                        IrTypeOperator.SAFE_CAST -> 3
                        IrTypeOperator.IMPLICIT_CAST -> 4
                        IrTypeOperator.IMPLICIT_NOTNULL -> 5
                        IrTypeOperator.IMPLICIT_COERCION_TO_UNIT -> 6
                        else -> throw uncovered(expression, "a ${expression.operator} type operator")
                    },
                )
                writeType(expression.typeOperand, function)
                writeType(expression.type, function)
                writeExpression(expression.argument, function, values)
            }
            is IrGetEnumValue -> {
                val enum = expression.symbol.owner.parentClassOrNull
                val classId = enum?.classId ?: throw uncovered(expression, "an enum entry without a class id")
                writeByte(17)
                writeString(classId.packageFqName.asString())
                val names = classId.relativeClassName.pathSegments()
                writeInt(names.size)
                for (name in names) writeString(name.asString())
                writeString(expression.symbol.owner.name.asString())
            }
            is IrGetObjectValue -> {
                val classId = expression.symbol.owner.classId
                    ?: throw uncovered(expression, "an object value without a class id")
                writeByte(11)
                writeString(classId.packageFqName.asString())
                val names = classId.relativeClassName.pathSegments()
                writeInt(names.size)
                for (name in names) writeString(name.asString())
            }
            else -> throw uncovered(expression, "an expression")
        }
    }

    private fun whenOriginTag(at: IrElement, origin: IrStatementOrigin?): Int = when (origin) {
        null -> 0
        IrStatementOrigin.IF -> 1
        IrStatementOrigin.WHEN -> 2
        IrStatementOrigin.ANDAND -> 3
        IrStatementOrigin.OROR -> 4
        else -> throw uncovered(at, "a when expression with origin $origin")
    }

    private fun callOriginTag(origin: IrStatementOrigin?): Int = when (origin) {
        IrStatementOrigin.EQEQ -> 1
        IrStatementOrigin.EXCLEQ -> 2
        IrStatementOrigin.EQEQEQ -> 3
        IrStatementOrigin.EXCLEQEQ -> 4
        IrStatementOrigin.LT -> 5
        IrStatementOrigin.LTEQ -> 6
        IrStatementOrigin.GT -> 7
        IrStatementOrigin.GTEQ -> 8
        IrStatementOrigin.GET_PROPERTY -> 9
        IrStatementOrigin.PLUS -> 10
        IrStatementOrigin.MINUS -> 11
        IrStatementOrigin.MUL -> 12
        IrStatementOrigin.DIV -> 13
        IrStatementOrigin.PERC -> 14
        IrStatementOrigin.IN -> 15
        IrStatementOrigin.NOT_IN -> 16
        IrStatementOrigin.RANGE -> 17
        IrStatementOrigin.RANGE_UNTIL -> 18
        in UPDATE_ORIGINS -> 18 + updateOriginTag(origin)
        else -> 0
    }

    /** The update [origin] stands for, 0 for an element that is not part of one. */
    private fun updateOriginTag(origin: IrStatementOrigin?): Int = UPDATE_ORIGINS.indexOf(origin) + 1

    private fun valueId(at: IrElement, value: IrValueDeclaration, values: List<IrValueDeclaration>): Int {
        val id = values.indexOf(value)
        if (id < 0) throw uncovered(at, "a value that is not a parameter or variable in scope")
        return id
    }

    private fun DataOutputStream.writeConstant(constant: IrConst, function: IrFunction?) {
        // An unsigned constant is its signed carrier's kind with the unsigned type.
        val unsigned = when (constant.type.classFqName?.asString()) {
            "kotlin.UByte" -> 10
            "kotlin.UShort" -> 11
            "kotlin.UInt" -> 12
            "kotlin.ULong" -> 13
            else -> null
        }
        if (unsigned != null && constant.kind != IrConstKind.Null) {
            writeByte(unsigned)
            when (unsigned) {
                10 -> writeByte((constant.value as Byte).toInt())
                11 -> writeShort((constant.value as Short).toInt())
                12 -> writeInt(constant.value as Int)
                else -> writeLong(constant.value as Long)
            }
            return
        }
        when (constant.kind) {
            IrConstKind.Boolean -> {
                writeByte(0)
                writeBoolean(constant.value as Boolean)
            }
            IrConstKind.Int -> {
                writeByte(1)
                writeInt(constant.value as Int)
            }
            IrConstKind.Long -> {
                writeByte(2)
                writeLong(constant.value as Long)
            }
            IrConstKind.String -> {
                writeByte(3)
                val text = constant.value as String
                // The wire carries UTF-8, which cannot spell an unpaired surrogate.
                if (!text.isWellFormedUtf16()) throw uncovered(constant, "a string constant with an unpaired surrogate")
                writeString(text)
            }
            IrConstKind.Null -> {
                writeByte(4)
                writeType(constant.type, function)
            }
            IrConstKind.Byte -> {
                writeByte(5)
                writeByte((constant.value as Byte).toInt())
            }
            IrConstKind.Short -> {
                writeByte(6)
                writeShort((constant.value as Short).toInt())
            }
            IrConstKind.Char -> {
                writeByte(7)
                writeShort((constant.value as Char).code)
            }
            IrConstKind.Float -> {
                writeByte(8)
                writeInt((constant.value as Float).toRawBits())
            }
            IrConstKind.Double -> {
                writeByte(9)
                writeLong((constant.value as Double).toRawBits())
            }
            else -> throw uncovered(constant, "a ${constant.kind} constant")
        }
    }

    /** The module's member function that [fake] inherits, if it inherits one. */
    private fun moduleDeclaration(fake: IrSimpleFunction): IrSimpleFunction? =
        fake.overriddenSymbols.firstNotNullOfOrNull { symbol ->
            val overridden = symbol.owner
            if (overridden.isFakeOverride) moduleDeclaration(overridden)
            else overridden.takeIf { functions[it] is ModuleCallee.Member || functions[it] is ModuleCallee.Accessor }
        }

    private fun DataOutputStream.writeCall(
        call: IrCall,
        function: IrFunction,
        values: MutableList<IrValueDeclaration>,
    ) {
        if (call.superQualifierSymbol != null) throw uncovered(call, "a super call")
        val callee = call.symbol.owner
        // A call of an inherited member names a declaration it inherits and the class inheriting it.
        val declared = if (callee.isFakeOverride) moduleDeclaration(callee) else null
        val inheritedBy = declared?.let { classPositions[callee.parent] }
        when (val module = functions[declared ?: callee]) {
            is ModuleCallee.TopLevel -> {
                writeByte(0)
                writeInt(module.file)
                writeInt(module.function)
            }
            is ModuleCallee.Member -> {
                writeByte(2)
                writeInt(module.file)
                writeInt(module.classIndex)
                writeInt(module.function)
                writeBoolean(inheritedBy != null)
                inheritedBy?.let { (file, classIndex) ->
                    writeInt(file)
                    writeInt(classIndex)
                }
            }
            is ModuleCallee.Accessor -> {
                writeByte(3)
                writeInt(module.file)
                writeBoolean(module.classIndex != null)
                module.classIndex?.let(::writeInt)
                writeInt(module.property)
                writeBoolean(module.setter)
                writeBoolean(inheritedBy != null)
                inheritedBy?.let { (file, classIndex) ->
                    writeInt(file)
                    writeInt(classIndex)
                }
            }
            // A constructor is not a simple function, so no call names one.
            is ModuleCallee.Constructor -> throw uncovered(call, "a constructor called as a function")
            null -> {
                writeByte(1)
                writeCallable(callee, call)
            }
        }
        writeByte(callOriginTag(call.origin))
        writeType(call.type, function)
        writeInt(call.typeArguments.size)
        for (argument in call.typeArguments) {
            writeType(argument ?: throw uncovered(call, "a call with a missing type argument"), function)
        }
        writeInt(call.arguments.size)
        for (argument in call.arguments) writeOptionalExpression(argument, function, values)
    }

    /** Each annotation as its class and the arguments it has; only constant ones are covered. */
    private fun DataOutputStream.writeAnnotations(annotations: List<IrConstructorCall>) {
        writeInt(annotations.size)
        for (call in annotations) writeAnnotation(call)
    }

    private fun DataOutputStream.writeAnnotation(call: IrConstructorCall) {
        if (call.typeArguments.isNotEmpty()) throw uncovered(call, "a generic annotation")
        val declaring = call.symbol.owner.parentClassOrNull ?: throw uncovered(call, "an annotation of no class")
        writeOwner(declaring, call)
        val written = call.symbol.owner.parameters.zip(call.arguments).filter { it.second != null }
        writeInt(written.size)
        for ((parameter, argument) in written) {
            writeString(parameter.name.asString())
            writeAnnotationValue(argument!!)
        }
    }

    private fun DataOutputStream.writeAnnotationValue(value: IrExpression) {
        writeOffsets(value)
        when (value) {
            is IrConst -> {
                writeByte(0)
                writeConstant(value, null)
            }
            is IrClassReference -> {
                writeByte(1)
                writeType(value.classType, null)
            }
            is IrGetEnumValue -> {
                writeByte(2)
                val entry = value.symbol.owner
                val declaring = entry.parentClassOrNull ?: throw uncovered(value, "an enum entry of no class")
                writeOwner(declaring, value)
                writeString(entry.name.asString())
            }
            is IrConstructorCall -> {
                writeByte(3)
                writeAnnotation(value)
            }
            is IrVararg -> {
                writeByte(4)
                writeInt(value.elements.size)
                for (element in value.elements) {
                    writeAnnotationValue(element as? IrExpression ?: throw uncovered(value, "a spread in an annotation argument"))
                }
            }
            else -> throw uncovered(value, "an annotation argument of this kind")
        }
    }

    private fun DataOutputStream.writeOwner(declaring: IrClass, at: IrElement) {
        val (packageName, classes) = owner(declaring, at)
        writeString(packageName)
        writeInt(classes.size)
        for (name in classes) writeString(name)
    }

    /** A call of one of the module's primary constructors, or of a dependency's constructor. */
    private fun DataOutputStream.writeConstructorCall(
        call: IrFunctionAccessExpression,
        function: IrFunction,
        values: MutableList<IrValueDeclaration>,
    ) {
        val callee = call.symbol.owner as? IrConstructor ?: throw uncovered(call, "a constructor call")
        if (call.typeArguments.isNotEmpty()) throw uncovered(call, "a generic constructor call")
        val module = constructors[callee]
        if (module != null) {
            writeByte(4)
            writeInt(module.file)
            writeInt(module.classIndex)
            writeInt(module.secondary?.let { it + 1 } ?: 0)
        } else {
            writeConstructor(callee, call)
        }
        writeByte(callOriginTag(call.origin))
        writeType(call.type, function)
        writeInt(0)
        writeInt(call.arguments.size)
        for (argument in call.arguments) writeOptionalExpression(argument, function, values)
    }

    /** A dependency's constructor, named by its class and signature as [readCallable] reads it. */
    private fun DataOutputStream.writeConstructor(callee: IrConstructor, at: IrElement) {
        val declaring = callee.parentClassOrNull
        if (declaring == null || declaring.isInner || callee.parameters.any { it.kind != IrParameterKind.Regular }) {
            throw uncovered(at, "a call of the constructor of ${declaring?.name}")
        }
        writeByte(1)
        writeByte(2)
        val (packageName, classes) = owner(declaring, at)
        writeString(packageName)
        writeInt(classes.size)
        for (name in classes) writeString(name)
        writeInt(0)
        writeInt(0)
        writeBoolean(false)
        writeInt(callee.parameters.size)
        for (parameter in callee.parameters) writeType(parameter.type, null)
    }

    /** [callee] named by its owner and signature, as [readCallable] reads it. */
    private fun DataOutputStream.writeCallable(callee: IrSimpleFunction, at: IrElement) {
        // An accessor is named by its property, as its getter or its setter.
        val property = callee.correspondingPropertySymbol?.owner
        writeByte(
            when {
                property == null -> 0
                callee == property.getter -> 1
                callee == property.setter -> 3
                else -> throw uncovered(at, "an accessor that is neither its property's getter nor its setter")
            },
        )
        val (packageName, classes) = owner(callee.parent, at)
        writeString(packageName)
        writeInt(classes.size)
        for (name in classes) writeString(name)
        writeString((property?.name ?: callee.name).asString())
        writeInt(callee.typeParameters.size)
        fun ofKind(kind: IrParameterKind) = callee.parameters.filter { it.kind == kind }
        val context = ofKind(IrParameterKind.Context)
        writeInt(context.size)
        for (parameter in context) writeType(parameter.type, callee)
        val receiver = ofKind(IrParameterKind.ExtensionReceiver).singleOrNull()
        writeBoolean(receiver != null)
        if (receiver != null) writeType(receiver.type, callee)
        val regular = ofKind(IrParameterKind.Regular)
        writeInt(regular.size)
        for (parameter in regular) writeType(parameter.type, callee)
    }

    /** The package and the class names, outermost first, that [parent] is named by. */
    private fun owner(parent: IrDeclarationParent, at: IrElement): Pair<String, List<String>> = when (parent) {
        is IrPackageFragment -> parent.packageFqName.asString() to emptyList()
        is IrClass -> {
            val rawClassId = parent.classId ?: throw uncovered(at, "a call to a member of a local class")
            val classId = outputClassId(rawClassId)
            classId.packageFqName.asString() to classId.relativeClassName.pathSegments().map { it.asString() }
        }
        else -> throw uncovered(at, "a call to a local function")
    }

    /** [type] as [readType] reads it, its type parameters named by the declaration that owns them. */
    private fun DataOutputStream.writeType(type: IrType, function: IrFunction?) {
        if (type !is IrSimpleType) throw Refused("krusty's plugin IR does not cover the type ${type.render()} yet")
        when (val classifier = type.classifier) {
            is IrClassSymbol -> {
                val rawClassId = classifier.owner.classId
                    ?: throw Refused("krusty's plugin IR does not cover the local class type ${type.render()} yet")
                val classId = outputClassId(rawClassId)
                writeByte(0)
                writeString(classId.packageFqName.asString())
                val names = classId.relativeClassName.pathSegments()
                writeInt(names.size)
                for (name in names) writeString(name.asString())
                writeInt(type.arguments.size)
                for (argument in type.arguments) writeArgument(argument, function)
            }
            is IrTypeParameterSymbol -> {
                val parameter = classifier.owner
                writeByte(1)
                when (val parent = parameter.parent) {
                    function -> writeByte(0)
                    is IrClass -> {
                        val rawClassId = parent.classId
                            ?: throw Refused("krusty's plugin IR does not cover a local class's type parameter yet")
                        val classId = outputClassId(rawClassId)
                        writeByte(1)
                        writeString(classId.packageFqName.asString())
                        val names = classId.relativeClassName.pathSegments()
                        writeInt(names.size)
                        for (name in names) writeString(name.asString())
                    }
                    else -> throw Refused("krusty's plugin IR does not cover the type parameter ${type.render()} yet")
                }
                writeInt(parameter.index)
                writeBoolean(type.nullability == SimpleTypeNullability.DEFINITELY_NOT_NULL)
            }
            else -> throw Refused("krusty's plugin IR does not cover the type ${type.render()} yet")
        }
        writeBoolean(type.isMarkedNullable())
        // A type annotation travels as its class alone, so one that carries anything more would
        // come back as a different annotation.
        val annotations = type.annotations.map { annotation ->
            if (annotation.typeArguments.isNotEmpty() || annotation.arguments.any { it != null }) {
                throw Refused("krusty's plugin IR does not cover the type annotation ${annotation.render()} yet")
            }
            val rawClassId = annotation.symbol.owner.parentClassOrNull?.classId
                ?: throw Refused("krusty's plugin IR does not cover the type annotation ${annotation.render()} yet")
            outputClassId(rawClassId)
        }
        writeInt(annotations.size)
        for (annotation in annotations) {
            writeString(annotation.packageFqName.asString())
            val names = annotation.relativeClassName.pathSegments()
            writeInt(names.size)
            for (name in names) writeString(name.asString())
        }
    }

    private fun DataOutputStream.writeArgument(argument: IrTypeArgument, function: IrFunction?) {
        when (argument) {
            is IrStarProjection -> writeByte(0)
            is IrTypeProjection -> {
                writeByte(
                    when (argument.variance) {
                        Variance.INVARIANT -> 1
                        Variance.IN_VARIANCE -> 2
                        Variance.OUT_VARIANCE -> 3
                    },
                )
                writeType(argument.type, function)
            }
        }
    }

    private fun DataOutputStream.writeOffsets(element: IrElement) {
        writeInt(element.startOffset)
        writeInt(element.endOffset)
    }

    private fun uncovered(element: IrElement, what: String) = Refused(
        "a plugin produced $what, which krusty's plugin IR does not cover yet: ${element.render().lineSequence().first()}",
    )
}

/** Whether every surrogate in the string is half of a pair, as UTF-8 needs. */
private fun String.isWellFormedUtf16(): Boolean {
    var index = 0
    while (index < length) {
        val unit = this[index]
        when {
            unit.isHighSurrogate() -> {
                if (index + 1 >= length || !this[index + 1].isLowSurrogate()) return false
                index += 2
            }
            unit.isLowSurrogate() -> return false
            else -> index++
        }
    }
    return true
}
