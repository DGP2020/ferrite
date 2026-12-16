# Clang JSON AST Dump for C Semantic Analysis

Tree-sitter cannot expand macros or resolve types across headers, while direct libclang FFI bindings require local LLVM development headers and fragile platform-specific linking. We invoke `clang -Xclang -ast-dump=json -fsyntax-only` when `clang` is available on `PATH`, filtering declarations to the target translation unit and extracting `CallExpr` callees with `serde_json`, and fall back to a lexical C extractor when `clang` is not installed. (Separate `clang -E -dM` macro-table extraction is deferred.)
