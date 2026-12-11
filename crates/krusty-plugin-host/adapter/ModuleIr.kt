package krusty.pluginhost

import org.jetbrains.kotlin.descriptors.DescriptorVisibilities
import org.jetbrains.kotlin.descriptors.DescriptorVisibility
import org.jetbrains.kotlin.fir.pipeline.Fir2IrActualizedResult
import org.jetbrains.kotlin.ir.IrStatement
import org.jetbrains.kotlin.ir.builders.declarations.addValueParameter
import org.jetbrains.kotlin.ir.builders.declarations.buildFun
import org.jetbrains.kotlin.ir.builders.declarations.buildVariable
import org.jetbrains.kotlin.ir.declarations.IrDeclarationOrigin
import org.jetbrains.kotlin.ir.declarations.IrFile
import org.jetbrains.kotlin.ir.declarations.IrSimpleFunction
import org.jetbrains.kotlin.ir.declarations.IrValueDeclaration
import org.jetbrains.kotlin.ir.declarations.IrVariable
import org.jetbrains.kotlin.ir.expressions.IrBlockBody
import org.jetbrains.kotlin.ir.expressions.IrBranch
import org.jetbrains.kotlin.ir.expressions.IrCatch
import org.jetbrains.kotlin.ir.expressions.IrExpression
import org.jetbrains.kotlin.ir.expressions.IrStatementOrigin
import org.jetbrains.kotlin.ir.expressions.impl.IrBlockImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrBranchImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrCallImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrCatchImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrConstImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrFunctionExpressionImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrGetValueImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrReturnImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrSetValueImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrStringConcatenationImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrThrowImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrTryImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrWhenImpl
import org.jetbrains.kotlin.ir.symbols.IrClassSymbol
import org.jetbrains.kotlin.ir.symbols.IrSimpleFunctionSymbol
import org.jetbrains.kotlin.ir.types.IrType
import org.jetbrains.kotlin.ir.types.IrTypeArgument
import org.jetbrains.kotlin.ir.types.createType
import org.jetbrains.kotlin.ir.types.impl.IrStarProjectionImpl
import org.jetbrains.kotlin.ir.types.impl.makeTypeProjection
import org.jetbrains.kotlin.ir.util.NaiveSourceBasedFileEntryImpl
import org.jetbrains.kotlin.ir.util.classId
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
 * a body can call any function of the module, then every body.
 */
internal class ModuleBuilder(private val ir: Fir2IrActualizedResult) {
    private val builtIns = ir.irBuiltIns
    private val factory = ir.pluginContext.irFactory

    /** The module's functions, by file and then by position in it, as krusty numbers them. */
    private val functions = mutableListOf<List<IrSimpleFunction>>()

    /** Maps JVM alias-resolved `ClassId`s back to the class `ClassId` krusty sent. */
    val remappedClasses = HashMap<ClassId, ClassId>()

    /**
     * Reads the module's files and builds them, unattached to the session's module: each file, in
     * krusty's order, with the text krusty sent for it.
     */
    fun read(input: DataInputStream): Map<IrFile, String> {
        val files = input.readList { readFile() }
        for ((file, bodies) in files) {
            for ((function, body) in file.declarations.filterIsInstance<IrSimpleFunction>().zip(bodies)) {
                function.body = body.build(function)
            }
        }
        return files.associate { (file, _) -> file to texts.getValue(file) }
    }

    private val texts = HashMap<IrFile, String>()

    /** A file with its functions declared, and each function's body still to build. */
    private fun DataInputStream.readFile(): Pair<IrFile, List<BodyReader>> {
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
        val bodies = mutableListOf<BodyReader>()
        val declared = readList {
            val (function, body) = readFunction(file)
            bodies += body
            function
        }
        functions += declared
        file.declarations += declared
        return file to bodies
    }

    private fun DataInputStream.readFunction(file: IrFile): Pair<IrSimpleFunction, BodyReader> {
        val start = readInt()
        val end = readInt()
        val name = readString()
        val visibility = readVisibility()
        val function = factory.buildFun {
            startOffset = start
            endOffset = end
            this.name = Name.identifier(name)
            this.visibility = visibility
            origin = IrDeclarationOrigin.DEFINED
        }
        function.parent = file
        val parameters = readParameters()
        for (parameter in parameters) {
            function.addValueParameter {
                startOffset = parameter.start
                endOffset = parameter.end
                this.name = Name.identifier(parameter.name)
                type = parameter.type(function)
            }
        }
        function.returnType = readType(function)
        return function to BodyReader(readBody())
    }

    private fun DataInputStream.readParameters(): List<Parameter> =
        readList { Parameter(readInt(), readInt(), readString(), readTypeNode()) }

    private class Parameter(val start: Int, val end: Int, val name: String, val type: (IrSimpleFunction) -> IrType)

    private fun DataInputStream.readVisibility(): DescriptorVisibility = when (val tag = readByte().toInt()) {
        0 -> DescriptorVisibilities.PUBLIC
        1 -> DescriptorVisibilities.INTERNAL
        2 -> DescriptorVisibilities.PRIVATE
        else -> throw Refused("unknown visibility $tag")
    }

    /** A body as read, built once every function of the module is declared. */
    private inner class BodyReader(private val body: Body) {
        fun build(function: IrSimpleFunction): IrBlockBody {
            val values = function.parameters.toMutableList<IrValueDeclaration>()
            return buildInScope(function, values)
        }

        fun buildInScope(function: IrSimpleFunction, values: MutableList<IrValueDeclaration>): IrBlockBody =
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
        fun build(function: IrSimpleFunction, values: MutableList<IrValueDeclaration>): IrStatement
    }

    private fun Node.expression(function: IrSimpleFunction, values: MutableList<IrValueDeclaration>) =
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
    ): (IrSimpleFunction, MutableList<IrValueDeclaration>) -> IrVariable {
        val start = readInt()
        val end = readInt()
        val name = readString()
        val type = readTypeNode()
        val mutable = readBoolean()
        val initializer = readOptionalExpression()
        return { function, values ->
            val variable = buildVariable(
                function, start, end, origin, Name.identifier(name), type(function), mutable,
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
            0 -> readConstant(start, end)
            1 -> {
                val id = readInt()
                Node { _, values -> IrGetValueImpl(start, end, value(values, id).symbol, null) }
            }
            2 -> {
                val id = readInt()
                val to = readExpression()
                Node { function, values ->
                    IrSetValueImpl(
                        start, end, builtIns.unitType, value(values, id).symbol, to.expression(function, values),
                        IrStatementOrigin.EQ,
                    )
                }
            }
            3 -> {
                val value = readExpression()
                Node { function, values ->
                    IrReturnImpl(start, end, builtIns.nothingType, function.symbol, value.expression(function, values))
                }
            }
            4 -> readCall(start, end)
            5 -> readBlock(start, end)
            6 -> readStringConcatenation(start, end)
            7 -> readFunctionExpression(start, end)
            8 -> readWhen(start, end)
            9 -> readThrow(start, end)
            10 -> readTry(start, end)
            else -> throw Refused("unknown expression kind $tag")
        }
    }

    private fun DataInputStream.readBlock(start: Int, end: Int): Node {
        val type = readTypeNode()
        val statements = readList { readStatement() }
        return Node { function, values ->
            withScope(values) {
                IrBlockImpl(start, end, type(function), null, statements.map { it.build(function, values) })
            }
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
                }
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
        val parameter: (IrSimpleFunction, MutableList<IrValueDeclaration>) -> IrVariable,
        val result: Node,
    )

    private fun value(values: List<IrValueDeclaration>, id: Int): IrValueDeclaration =
        values.getOrNull(id) ?: throw Refused("value $id is not in scope")

    private fun DataInputStream.readConstant(start: Int, end: Int): Node = when (val tag = readByte().toInt()) {
        0 -> {
            val value = readBoolean()
            Node { _, _ -> IrConstImpl.boolean(start, end, builtIns.booleanType, value) }
        }
        1 -> {
            val value = readInt()
            Node { _, _ -> IrConstImpl.int(start, end, builtIns.intType, value) }
        }
        2 -> {
            val value = readLong()
            Node { _, _ -> IrConstImpl.long(start, end, builtIns.longType, value) }
        }
        3 -> {
            val value = readString()
            Node { _, _ -> IrConstImpl.string(start, end, builtIns.stringType, value) }
        }
        4 -> {
            val type = readTypeNode()
            Node { function, _ -> IrConstImpl.constNull(start, end, type(function)) }
        }
        5 -> {
            val value = readByte()
            Node { _, _ -> IrConstImpl.byte(start, end, builtIns.byteType, value) }
        }
        6 -> {
            val value = readShort()
            Node { _, _ -> IrConstImpl.short(start, end, builtIns.shortType, value) }
        }
        7 -> {
            val value = readUnsignedShort().toChar()
            Node { _, _ -> IrConstImpl.char(start, end, builtIns.charType, value) }
        }
        8 -> {
            val value = Float.fromBits(readInt())
            Node { _, _ -> IrConstImpl.float(start, end, builtIns.floatType, value) }
        }
        9 -> {
            val value = Double.fromBits(readLong())
            Node { _, _ -> IrConstImpl.double(start, end, builtIns.doubleType, value) }
        }
        else -> throw Refused("unknown constant kind $tag")
    }

    private fun DataInputStream.readCall(start: Int, end: Int): Node {
        val callee: () -> IrSimpleFunctionSymbol = when (val tag = readByte().toInt()) {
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
                if (identity.kind == CallableKind.CONSTRUCTOR) throw Refused("$identity is a constructor, not a function or an accessor")
                ({ resolveFunction(ir, identity, remappedClasses).symbol })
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
            val property = symbol.owner.correspondingPropertySymbol?.owner
            val origin = explicitOrigin ?: when {
                property == null -> null
                symbol.owner == property.getter -> IrStatementOrigin.GET_PROPERTY
                symbol.owner == property.setter -> IrStatementOrigin.EQ
                else -> null
            }
            val call = IrCallImpl(start, end, type(function), symbol, typeArguments.size, origin, null)
            typeArguments.forEachIndexed { index, argument -> call.typeArguments[index] = argument(function) }
            arguments.forEachIndexed { index, argument -> call.arguments[index] = argument?.expression(function, values) }
            call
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
        else -> throw Refused("unknown call origin $tag")
    }

    /** A type read before the function whose type parameters it may name is known. */
    private fun DataInputStream.readTypeNode(): (IrSimpleFunction) -> IrType {
        val identity = readType()
        return { function -> irType(identity, function) }
    }

    private fun DataInputStream.readType(function: IrSimpleFunction): IrType = irType(readType(), function)

    private fun resolveClass(requested: ClassId, describe: () -> String): IrClassSymbol {
        val symbol = ir.pluginContext.referenceClass(requested)
            ?: throw Refused("${describe()} names no class on the session's classpath")
        recordRemappedClass(remappedClasses, requested, symbol.owner.classId)
        return symbol
    }

    private fun irType(identity: TypeIdentity, function: IrSimpleFunction): IrType {
        if (identity.annotations.isNotEmpty()) {
            throw Refused("the plugin host cannot build annotated types yet: ${identity.annotations.joinToString()}")
        }
        return when (identity) {
            is ClassType -> {
                val symbol = resolveClass(identity.classifier.classId) { "${identity.classifier}" }
                symbol.createType(identity.nullable, identity.arguments.map { irArgument(it, function) })
            }
            is TypeParameterType -> throw Refused(
                "the plugin host cannot build a module function's type parameters yet",
            )
        }
    }

    private fun irArgument(identity: ArgumentIdentity, function: IrSimpleFunction): IrTypeArgument = when (identity) {
        Star -> IrStarProjectionImpl
        is Projection -> makeTypeProjection(irType(identity.type, function), identity.variance)
    }
}
