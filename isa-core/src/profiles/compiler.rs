//! Compiler support used by the procedural macro.

/// Whether the compiler has the Rust 1.89 target-feature stabilizations.
pub const AT_LEAST_1_89: bool = cfg!(rustc_at_least_1_89);

/// Whether the compiler has stable s390x vector target features.
pub const AT_LEAST_1_93: bool = cfg!(rustc_at_least_1_93);

/// Whether the compiler supports the second set of ratified RISC-V target features.
pub const AT_LEAST_1_94: bool = cfg!(rustc_at_least_1_94);

/// Built-in x86-64 targets on older compilers, used to exclude custom target specifications.
pub const BUILTIN_X86_64_TARGETS: Option<&str> = option_env!("ISA_BUILTIN_X86_64_TARGETS");
