# isa-dispatch

`#[isa]` compiles a Rust function or method for several instruction sets.
The public entry selects a supported variant and caches the choice. A build
that guarantees the target features can use a single variant directly.

**Contents**

1. [Quick start](#quick-start)
    1. [Generated Rust for an AVX2 check](#generated-rust-for-an-avx2-check)
    2. [Calls between specialized functions](#calls-between-specialized-functions)
    3. [Method example on x86-64](#method-example-on-x86-64)
2. [Where to use `#[isa]`](#where-to-use-isa)
    1. [Example with a byte loop and file I/O](#example-with-a-byte-loop-and-file-io)
3. [ISA profiles](#isa-profiles)
    1. [Additional features](#additional-features)
4. [Feature checks](#feature-checks)
    1. [Compile-time return paths](#compile-time-return-paths)
5. [Build settings](#build-settings)
    1. [Shared build policy](#shared-build-policy)
    2. [Legacy x86-64 settings](#legacy-x86-64-settings)
6. [Identical code folding](#identical-code-folding)
    1. [Linker settings](#linker-settings)
7. [Architecture reference](#architecture-reference)
    1. [x86](#x86)
    2. [Arm](#arm)
    3. [LoongArch](#loongarch)
    4. [PowerPC and MIPS](#powerpc-and-mips)
    5. [s390x](#s390x)
    6. [Wasm](#wasm)
    7. [RISC-V](#risc-v)
8. [License](#license)

## Quick start

Add the `isa-dispatch` crate to your Cargo dependencies. The minimum supported
Rust version is **1.85**.

### Generated Rust for an AVX2 check

```rust
use isa_dispatch::isa;

#[cfg(target_arch = "x86_64")]
#[isa(x86_64(v3))]
fn block_width() -> u8 {
    if std::is_x86_feature_detected!("avx2") {
        32
    } else {
        16
    }
}
```

In a runtime-dispatched build without global AVX2, the match arms for V1–V3
look like this after the compiler applies the conditions.

```rust
0 | 1 => { 16 },
2u8 => { 16 },
3u8 => { 32 },
```

The resolver caches the selected variant. In the V3 body, the function
returns `32` directly. With a V4 ceiling, V4 also keeps this branch.

### Calls between specialized functions

```rust
use isa_dispatch::isa;

fn main() {
    assert_eq!(count_equal(b"banana", b'a'), 3);
    assert_eq!(count_both(b"banana", b"apple", b'a'), 4);
}

#[isa]
fn count_equal(input: &[u8], byte: u8) -> usize {
    input.iter().filter(|&&value| value == byte).count()
}

#[isa]
fn count_both(left: &[u8], right: &[u8], byte: u8) -> usize {
    count_equal(left, byte) + count_equal(right, byte)
}
```

- **Call from another specialized body.** When `count_both` selects V3, both
  calls go directly to the V3 body of `count_equal`.
- **Standalone call.** `count_equal` selects and caches its own variant.
- **Across packages.** A call can reuse the caller's ISA when the packages
  are compatible, the macro can resolve the call, and the caller meets the
  callee's requirements.

Apply `#[isa]` to a **function**, **method**, **impl**, or **trait with method
bodies**. An impl or trait sets the default for its methods. A method can
override it with its own attribute.

### Method example on x86-64

```rust
use isa_dispatch::isa;

pub struct Block(pub [u32; 8]);

#[isa]
impl Block {
    pub fn add(&mut self, rhs: &Self) {
        for (left, &right) in self.0.iter_mut().zip(&rhs.0) {
            *left = left.wrapping_add(right);
        }
    }
}
```

In an optimized x86-64 build, **V2** uses two 128-bit adds and **V3** uses one
256-bit add. The generated method bodies include the following instructions.

```asm
# Block::add V2
paddd   %xmm0, %xmm1
# …
paddd   %xmm0, %xmm1

# Block::add V3
vmovdqu (%rdi), %ymm0
vpaddd  (%rsi), %ymm0, %ymm0
vmovdqu %ymm0, (%rdi)
vzeroupper
retq
```

## Where to use `#[isa]`

- **Specialize the work that changes with the instruction set.** A loop over
  independent elements gives the compiler room to vectorize.
- **Keep shared work in the caller.** I/O, allocation, and error handling
  can stay outside the specialized function when they are shared across profiles.

### Example with a byte loop and file I/O

```rust
extern crate alloc;

use alloc::vec::Vec;
use isa_dispatch::isa;
use std::{
    fs::{
        read,
        write, //
    },
    io::Result, //
};

// ✅ Good
// Specialize the loop. Keep I/O in the caller.
#[isa]
fn invert_bytes(bytes: &mut [u8]) {
    for byte in bytes {
        *byte = !*byte;
    }
}

fn invert_file(input: &str, output: &str) -> Result<()> {
    let mut bytes: Vec<u8> = read(input)?;
    // Dispatch to the selected ISA variant
    // before entering the loop.
    invert_bytes(&mut bytes);
    write(output, bytes)
}

// ✗ Bad
// Every ISA variant also contains the file I/O and cleanup.
#[isa]
fn invert_file_specialized(input: &str, output: &str) -> Result<()> {
    let mut bytes: Vec<u8> = read(input)?;
    for byte in &mut bytes {
        *byte = !*byte;
    }
    write(output, bytes)
}
```

In an optimized x86-64 build, both loops emit `pxor` on XMM registers in
V1/V2 and `vpxor` on YMM registers in V3. Each `invert_file_specialized`
variant also repeats the call sites for reading, writing, and releasing
the buffer.

## ISA profiles

Each level includes the preceding level and adds the features shown with `+`.
A V1 entry called **base** uses the ordinary Rust target and its compiler
feature flags.

- **One item.** Use `#[isa(loongarch64(v3))]` to set its ceiling to V3.
- **Plain `#[isa]`.** Enable a Cargo feature such as `isa-dispatch/loongarch64_v3`.
  The highest enabled Cargo level for each architecture wins.
- **The whole build.** Use [`ISA_DISPATCH_MAX`](#shared-build-policy) to cap
  both. Compiler feature flags still apply, including features above the ceiling.

The macro falls back to an available implementation when a profile requires
a newer compiler.

### Additional features

Attach a feature bundle to an item that needs additional instructions.

```rust
#[isa(x86_64(v3, aes), aarch64(v1, aes))]
fn process_block(block: &mut [u8; 16]) {
    // ...
}
```

- **Selection.** The bundle requires all listed features.
- **Feature names.** Use compiler feature names and quote names containing
  punctuation. Guard architecture-specific source with `cfg(target_arch = "...")`.
- **Build-wide features on x86-64.** When the compiler already guarantees the
  whole bundle, each ordinary ISA level inherits it and the macro emits one
  body per level.

## Feature checks

- **Compile-time checks.** Inside specialized bodies, `#[cfg(target_feature = "...")]`,
  `cfg!` and `cfg_if!` see both build-time features and features guaranteed
  by the generated variant. Keep the referenced backends available to the
  macro. A crate-level `#[cfg]` can exclude them before it expands.
- **Runtime checks.** `#[isa]` folds direct `std::arch::is_*_feature_detected!`
  queries when the variant establishes the result. This applies to x86, Arm,
  AArch64, LoongArch, RISC-V, and s390x. The `std::is_x86_feature_detected!`
  spelling also works.
- **Whole-body feature chains.** An `if / else if / else` chain of supported
  standard detectors supplies candidates in source order. A complementary
  pair of `#[cfg]` blocks or a fully qualified `::cfg_if::cfg_if!` chain can
  supply the same candidates. Alternatives joined by `||` or `any(...)`
  share one body specialized for their common features. With explicit profiles,
  independent source alternatives share one resolver with the profile fallback.
- **Expansion limit.** One condition can expand to at most 64 alternative
  feature sets. For example, `(aes || pclmulqdq) && avx2` yields two sets that
  select the same body. If a condition would exceed the limit, `#[isa]`
  preserves the source dispatch for the chain.
- **Build guarantees.** When compiler flags determine the first matching
  branch, the entry can use it directly.
- **Independent optional features** stay dynamic unless the variant guarantees
  them. For example, a RISC-V fallback can still detect individual extensions
  from an unavailable bundle.

### Compile-time return paths

- **Whole function.** When a leading `#[cfg(target_feature = "...")] return ...`
  selects the implementation for the current build, `#[isa]` emits a direct
  entry without a runtime dispatcher or cache slot.
- **Several architectures.** Combine `target_feature` with `target_arch` in
  `cfg(all(...))`. The first matching return wins.
- **Intermediate work.** A guarded block that computes an intermediate result
  still uses ordinary profile selection.

## Build settings

- **Runtime dispatch** uses `std` by default. Set `default-features = false`
  for `no_std`.
- **CPU detection at startup.** Call `isa_dispatch::detect()` before the first
  dispatched call to initialize the CPU feature cache. Each entry still
  selects and caches its variant on first use by default.
- **Entry selection at startup.** The Cargo feature `startup` resolves linked
  entries at startup on supported platforms.

### Shared build policy

Set these variables for the whole Cargo build so annotated functions in
different packages share the same profile policy.

- **`ISA_DISPATCH_MAX`** caps both the Cargo ceiling and explicit item profiles.
  A single level such as `v2` applies to all numbered profiles. For separate
  ceilings, use the selectors in the [architecture reference](#architecture-reference)
  and `riscv_vector` for the RISC-V vector branch. A cap that lowers an explicit profile also
  drops its attached bundle. Compiler flags still apply, including features
  above the cap.
- **`ISA_DISPATCH_FIXED=1`** disables the macro's runtime dispatcher on all
  targets. The macro uses the highest allowed profile guaranteed by the
  compiler, or the ordinary body if none applies. `0` is the default. Use
  Cargo `--target` when setting target CPU flags to keep them off host tools.

Example `.cargo/config.toml` for a fixed build.

```toml
[env]
ISA_DISPATCH_MAX = "x86_64=v3,aarch64=v2,s390x=v3"
ISA_DISPATCH_FIXED = "1"
```

### Legacy x86-64 settings

- `ISA_DISPATCH_X86_MAX` caps plain `#[isa]` on x86-64.
- `ISA_DISPATCH_X86_FIXED=1` enables fixed mode for x86-64 alone.

Both settings combine with the shared policy.

## Identical code folding

Generated variants can compile to identical machine code. Enable identical
code folding (ICF) in the final application to let the linker share their
bodies. The macro can warn when it emits multiple variants and sees no
supported ICF settings.

### Linker settings

**Linux with LLD.** Use your target triple in `.cargo/config.toml` and pass it
to Cargo with `--target`.

```toml
[target.x86_64-unknown-linux-gnu]
rustflags = [
    "-Clink-arg=-fuse-ld=lld",
    "-Cllvm-args=-addrsig",
    "-Clink-arg=-Wl,--icf=safe",
]
```

- **Windows with MSVC LINK.** Use `/OPT:ICF`.
- **Windows with `lld-link`.** Use `/OPT:SAFEICF` and `-Cllvm-args=-addrsig`.
- **macOS with `ld64.lld`.** Use `--icf=safe` and `-Cllvm-args=-addrsig`.

**Verify folding.** Compare variant addresses in the linked binary with
`llvm-nm --numeric-sort` before stripping.

## Architecture reference

[x86](#x86) · [Arm](#arm) · [LoongArch](#loongarch) · [PowerPC and MIPS](#powerpc-and-mips) ·
[s390x](#s390x) · [Wasm](#wasm) · [RISC-V](#risc-v)

### x86

- **x86-64** (`x86_64`). Cargo `x86_64_v1`–`x86_64_v4`, default V3.
  - **V1** FXSR, SSE, SSE2
  - **V2** + SSE3, SSSE3, SSE4.1, SSE4.2, POPCNT, CMPXCHG16B
  - **V3** + AVX, AVX2, BMI1, BMI2, F16C, FMA, LZCNT, MOVBE, XSAVE
  - **V4** + AVX512F, AVX512BW, AVX512CD, AVX512DQ, AVX512VL
- **32-bit x86** (`x86_32`). Cargo `x86_32_v1`–`x86_32_v3`, default V1.
  - **V1** SSE, SSE2
  - **V2** + SSE3, SSSE3, SSE4.1, SSE4.2
  - **V3** + AVX, AVX2

- **Compiler requirements.** Runtime-selected x86-64 V4 requires Rust 1.89.
  The 32-bit x86 specialization path requires a build target that guarantees SSE2.

### Arm

- **AArch64** (`aarch64`). Cargo `aarch64_v1`–`aarch64_v3`, default V1.
  - **V1** NEON
  - **V2** + SVE
  - **V3** + SVE2
- **ARM64EC** (`arm64ec`). Cargo `arm64ec_v1`.
  - **V1** NEON
- **ARMv7** (`armv7`). Cargo `armv7_v1`–`armv7_v2`, default V1 unless NEON
  generation is enabled.
  - **V1** base
  - **V2** + NEON

- **AArch64 soft-float** targets use the ordinary body.
- **ARMv7 runtime dispatch.** Enable `isa-dispatch/armv7_v2` on nightly and
  add `#![feature(arm_target_feature)]` at the root of each consuming crate.
  CPUs without NEON use the ordinary body. A build that guarantees NEON
  selects it at compile time.

### LoongArch

- **LoongArch32 and LoongArch64** (`loongarch32`, `loongarch64`). Cargo
  `loongarch32_v1`–`loongarch32_v3` and `loongarch64_v1`–`loongarch64_v3`,
  default V2.
  - **V1** base
  - **V2** + LSX with F and D
  - **V3** + LASX

**Compiler requirements.** LoongArch SIMD requires Rust 1.89.
LoongArch32 selects its level at build time.

### PowerPC and MIPS

- **PowerPC32 and PowerPC64** (`powerpc`). Cargo `powerpc_v1`–`powerpc_v5`,
  default V1 unless vector generation is enabled.
  - **V1** base
  - **V2** + AltiVec
  - **V3** + VSX
  - **V4** + POWER8 vector instructions
  - **V5** + POWER9 vector instructions
- **MIPS32 and MIPS64** (`mips`). Cargo `mips_v1`–`mips_v2`, default V1 unless
  MSA generation is enabled.
  - **V1** base
  - **V2** + MSA

**Compiler requirements.** Enable a Cargo level of V2 or higher on nightly
and add `#![feature(powerpc_target_feature)]` or
`#![feature(mips_target_feature)]` to the consuming crate. Linux builds can
select these profiles at runtime. MIPS requires FP64 before generating an
MSA variant to preserve the build target's FP register mode.

### s390x

- **s390x** (`s390x`). Cargo `s390x_v1`–`s390x_v5`, default V3.
  - **V1** base
  - **V2** + Vector
  - **V3** + Vector Enhancements 1
  - **V4** + Vector Enhancements 2
  - **V5** + Vector Enhancements 3

**Compiler requirements.** s390x vector codegen requires Rust 1.93.
Soft-float targets use the ordinary body.

### Wasm

- **Wasm32 and Wasm64** (`wasm`). Cargo `wasm_v1`–`wasm_v3`, default V2.
  - **V1** base
  - **V2** + SIMD128
  - **V3** + Relaxed SIMD

**Build-time selection.** For example, `wasm(v3)` selects Relaxed SIMD with
`-C target-feature=+relaxed-simd`.

### RISC-V

- `#[isa(riscv(b))]` selects the **B** branch for RV32 and RV64. The
  profile requires Zba + Zbb + Zbs. On Linux, the dispatcher can select
  the B variant at runtime. If the build guarantees all three features,
  the macro emits only the selected body.
- `#[isa(riscv(v(v1)))]` selects **V1** of the vector branch. Vector levels use
  compiler guarantees on nightly. For example, select V2 with `-C target-feature=+zve64x`.
  - **V1** Zve32x and a 32-bit minimum vector length
  - **V2** + Zve64x and a 64-bit minimum vector length
  - **V3** + full V, including vector floating point, F and D, and a 128-bit minimum vector length
- Cargo features `riscv_b` and `riscv_vector_v1`–`riscv_vector_v3`
  select the corresponding branch for a plain `#[isa]`. Plain `#[isa]`
  uses the base when Cargo enables zero or two branches. Use an explicit
  attribute to choose a branch for an item. `#[isa(riscv(v))]` uses the Cargo
  vector ceiling and defaults to V1.

Width-specific feature bundles such as `riscv64(zbb)` remain available.

## License

[MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE).
