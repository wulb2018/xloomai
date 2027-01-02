## X1001  Malformed XIR

The reader needs a complete XIR unit with canonical type names. Check the first reported token and any unqualified type. If the generated output fails this check, this is a fault in the compiler or in a file made by another tool. Report the command, tool versions and a small example without private data.

## X1002  Duplicate XIR name

Each definition in a scope needs a unique name. Look for a generator emitting the same declaration twice. If the generated output fails this check, this is a fault in the compiler or in a file made by another tool. Report the command, tool versions and a small example without private data.

## X1003  Unknown XIR reference

Every reference must resolve in the unit. A generator may have dropped a function, block or dependency while copying code. If the generated output fails this check, this is a fault in the compiler or in a file made by another tool. Report the command, tool versions and a small example without private data.

## X1004  XIR type mismatch

An instruction needs operands of the declared types. Check the argument types and the kind of host member being used. If the generated output fails this check, this is a fault in the compiler or in a file made by another tool. Report the command, tool versions and a small example without private data.

## X1005  Wrong number of XIR values

Calls, returns and jumps must provide the exact number of values the destination expects. Compare both ends of the operation. If the generated output fails this check, this is a fault in the compiler or in a file made by another tool. Report the command, tool versions and a small example without private data.

## X1006  XIR value unavailable

A definition must be available on every path to its use. A branch may have skipped the instruction that defines the value. If the generated output fails this check, this is a fault in the compiler or in a file made by another tool. Report the command, tool versions and a small example without private data.

## X1007  Invalid XIR control flow

Each block needs a single final transfer of control. Check for missing terminators and jumps back to the entry block. If the generated output fails this check, this is a fault in the compiler or in a file made by another tool. Report the command, tool versions and a small example without private data.

## X1008  Invalid XIR function kind

Each function kind has a specific calling convention. Check the signature and whether the enclosing unit allows that function kind. If the generated output fails this check, this is a fault in the compiler or in a file made by another tool. Report the command, tool versions and a small example without private data.

## X1009  Misplaced XIR operation

Some instructions require a particular host context. A timer, for example, needs a step function. If the generated output fails this check, this is a fault in the compiler or in a file made by another tool. Report the command, tool versions and a small example without private data.

## X1010  Inconsistent XIR layout

The type table, frames and state must agree about sizes and offsets. If you generate XIR, include each referenced type and check that its fields fit. For example, an eight-byte field at offset eight cannot fit in a twelve-byte record. If the generated output fails this check, this is a fault in the compiler or in a file made by another tool. Report the command, tool versions and a small example without private data.

## X1011  Invalid XIR strand header

The header must describe the strand implemented by the unit. Compare its declarations with the generated entries. If the generated output fails this check, this is a fault in the compiler or in a file made by another tool. Report the command, tool versions and a small example without private data.

## X1012  Immediate value out of range

A literal operand must fit the instruction that carries it. Check the width and sign selected by the generator. If the generated output fails this check, this is a fault in the compiler or in a file made by another tool. Report the command, tool versions and a small example without private data.

## X1013  Unsupported XIR version

The reader must support the version declared in the file. Rebuild with matching tools before reporting a mismatch. If the generated output fails this check, this is a fault in the compiler or in a file made by another tool. Report the command, tool versions and a small example without private data.

## X1014  Test operation in a normal unit

Test host operations belong in test units. Check whether the producer selected the test entry point by mistake. If the generated output fails this check, this is a fault in the compiler or in a file made by another tool. Report the command, tool versions and a small example without private data.

## X1015  Invalid remote interface in XIR

A remote interface must use supported operations and wire types. Check for actions, paid calls and preview handles. If the generated output fails this check, this is a fault in the compiler or in a file made by another tool. Report the command, tool versions and a small example without private data.

## X1101  Lowering cannot translate a construct

A program can pass type checking before lowering encounters an unsupported construct. Include the target XIR version and the smallest expression that fails. If the generated output fails this check, this is a fault in the compiler or in a file made by another tool. Report the command, tool versions and a small example without private data.

## X1102  Module names collide in XIR

Two module names can produce the same encoded identifier. Rename one module and report both original paths. If the generated output fails this check, this is a fault in the compiler or in a file made by another tool. Report the command, tool versions and a small example without private data.

## X1103  Migration layouts coincide

A migration needs distinct source and destination structures. Check for differently named types with the same structure and report their declarations. If the generated output fails this check, this is a fault in the compiler or in a file made by another tool. Report the command, tool versions and a small example without private data.
