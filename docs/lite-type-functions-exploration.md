# Deferred exploration: compile-time type functions

This is not part of the initial Ogre Lite parser-extension contract.

The interview explored type-valued functions before the user chose to defer
that branch until its semantic model is coherent. Preserve these preferences
for a future design; they do not authorize syntax or implementation now:

- Type is a compile-time-only kind, with arrow kinds and higher-order kinds.
- No Type: Type rule, user-defined kind hierarchy, or universes for now.
- Type constructors can be curried and higher-order.
- Mixed type and ordinary value arguments are desired.
- Type-producing calls could appear where types are required.

Unresolved issues include classifier rules for mixed signatures, staging,
constant-evaluation operations and limits, namespace interactions, dependent
signature boundaries, and declaration syntax. No particular syntax from the
interview is accepted as an initial-language feature.

Resume this design independently after the runtime foundation is reviewed.
