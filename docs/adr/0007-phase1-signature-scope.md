# Phase 1 Signature Scope: Primitives, Slices, and Strings

To validate the core verification pipeline without getting stalled by complex aggregate layout mechanics, Phase 1 targets primitive scalars, bounded byte buffer slices (`&[u8]` / `&mut [u8]`), and NUL-terminated strings (`&str`). Scalar out-pointers (`T *out`), raw pointer returns, structs, unions, function pointers, and varargs are deferred until Phase 2.
