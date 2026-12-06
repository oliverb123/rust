# Building Rust `core` for the Ultra96-V2 PMU

The PMU uses a 32-bit little-endian MicroBlaze. On the `pmu-microblaze` branch, an x86-64 Linux host can build the unmodified Rust `core` library for it. The compiler patch supplies the C calling convention, a cross-built GCC library generates MicroBlaze assembly, and AMD's assembler encodes it in little-endian order.

## What the compiler patch does

The fork starts at upstream Rust `064405c5f7fb` (nightly `2026-12-03`). Stock `rustc` with the GCC backend can compile a small `#![no_core]` program for this target. Compiling `core` reaches `core::ffi::va_list`, where rustc needs to lower a C ABI signature and reports `no lowering implemented for microblaze`.

The patch adds a classifier for 32-bit little-endian MicroBlaze. It extends narrow integer arguments and returns to a machine word, passes sized by-value aggregates in 32-bit chunks, and returns aggregates through a caller-provided pointer. It also honors types that require indirect passing. [Patch commit](https://github.com/oliverb123/rust/commit/e4c06c595c73ee2e0be69ae77818b26c175f9a35) · [Classifier source](compiler/rustc_target/src/callconv/microblaze.rs)

## Build the cross-target `libgccjit`

`-Zcodegen-backend=gcc` selects `rustc_codegen_gcc`. That backend loads `libgccjit.so` on the host. GCC selects its target when the library is built, so we build an x86-64 shared library configured to emit MicroBlaze code. The GCC source revision for this branch is `e1c6e07b095d091177376a163da44039475e05e3`. Read the pin again when updating Rust. [GCC revision pin](compiler/rustc_codegen_gcc/libgccjit.version) · [Pinned GCC source](https://github.com/rust-lang/gcc/tree/e1c6e07b095d091177376a163da44039475e05e3)

Run these commands in Bash from the root of this Rust checkout. The paths shown are for `anchor`. The GCC build requires a host C/C++ toolchain, Make, Flex, Bison, and the GMP, MPFR and MPC development headers. The recorded configuration also builds `gccrs` for a separate experiment.

```bash
set -eu
rust_src=$PWD
work=$HOME/build/pmu-microblaze
mb=$HOME/amd/2026.2/gnu/microblaze/lin/bin
prefix=$HOME/.local/opt/ultra96-tools/pmu-gcc
mkdir -p "$work/gcc-build"
git init -q "$work/gcc-src"
git -C "$work/gcc-src" fetch --depth=1 https://github.com/rust-lang/gcc.git \
    "$(cat "$rust_src/compiler/rustc_codegen_gcc/libgccjit.version")"
git -C "$work/gcc-src" checkout --detach FETCH_HEAD

cd "$work/gcc-build"
CFLAGS="-O0 -g0" CXXFLAGS="-O0 -g0" "$work/gcc-src/configure" \
    --target=microblazeel-xilinx-elf --with-as="$mb/mb-as" --with-ld="$mb/mb-ld" \
    --enable-languages=c,jit,rust --enable-host-shared --enable-checking=release \
    --disable-bootstrap --disable-multilib --without-headers --disable-libssp \
    --disable-libsanitizer --disable-libquadmath --disable-libgomp --disable-nls \
    --disable-werror --disable-libstdcxx
make -j4 all-gcc MAKEINFO=true
test "$(gcc/xgcc -dumpmachine)" = microblazeel-xilinx-elf
install -D -s -m 755 "$(readlink -f gcc/libgccjit.so)" "$prefix/lib/libgccjit.so"
```

For rustc itself, the `anchor` checkout uses `rust.codegen-backends = ["gcc"]` in `bootstrap.toml`, with the native x86-64 `libgccjit` available to bootstrap. From the Rust checkout, `./x build --stage 1 compiler/rustc` produces `build/host/stage1/bin/rustc`. When this compiler builds PMU code, point `CG_GCCJIT_LIBRARY_PATH` at the cross-target library built above.

## Assemble and verify the little-endian library

The PMU build supplies `-mlittle-endian` to GCC. In this revision the backend sends the option to code generation only. Tracing the driver showed it invoking `mb-as` without `-EL`, which produced big-endian ELF objects. Giving the driver `-mlittle-endian` as well produced little-endian output in an isolated check. The workaround below assembles the compiler's textual `core.s` with explicit byte order. It replaces one object in the archive and preserves Rust's metadata. [Backend option handling](compiler/rustc_codegen_gcc/src/gcc_util.rs#L282-L284)

On `anchor`, the PMU project's build script runs the compile and assembly steps together.

```bash
"$HOME/ultra96-pmu/experiments/native-rust/build-core.sh" "$rust_src"
```

To run those steps from this fork alone, use the target description below in an empty output directory. With one codegen unit, the assembly file corresponds to exactly one archive member.

```bash
sys="$rust_src/build/host/stage1"
export CG_GCCJIT_LIBRARY_PATH="$prefix/lib/libgccjit.so"
export LD_LIBRARY_PATH="$sys/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export PATH="$mb:$PATH"
mkdir -p "$work"
cd "$(mktemp -d "$work/core.XXXXXX")"

cat > microblazeel.json <<'JSON'
{
  "arch": "microblaze",
  "llvm-target": "microblazeel-xilinx-none",
  "data-layout": "e-m:e-p:32:32-i64:32-f64:32-i128:32-n32-S32",
  "target-pointer-width": 32,
  "max-atomic-width": 0,
  "atomic-cas": false,
  "panic-strategy": "abort",
  "relocation-model": "static",
  "linker": "mb-gcc",
  "linker-flavor": "gnu-cc",
  "dynamic-linking": false,
  "executables": true
}
JSON

"$sys/bin/rustc" -Zcodegen-backend=gcc -Zunstable-options --target "$PWD/microblazeel.json" \
    --edition=2024 --crate-name core --crate-type=rlib -Cpanic=abort -Copt-level=s \
    -Ccodegen-units=1 -Cembed-bitcode=no \
    '-Cllvm-args=-mcpu=v9.2 -mlittle-endian -mxl-soft-mul -mxl-barrel-shift -mxl-pattern-compare' \
    --emit=asm,link "$rust_src/library/core/src/lib.rs"

mapfile -t objects < <(mb-ar t libcore.rlib | grep -E '\.rcgu\.o$')
test "${#objects[@]}" -eq 1
member=${objects[0]}
mb-as -EL -o "$member" core.s
mb-ar rDs libcore.rlib "$member"
mb-ar p libcore.rlib "$member" > archived-core.o
mb-readelf -h archived-core.o
```

The expected header is **ELF32**, **little endian**, **Xilinx MicroBlaze**. The resulting `libcore.rlib` is an input to a firmware link. Two small `#![no_core]` functions have run on the PMU. This build of full `core` has passed compilation and archive inspection. Its C ABI behavior and execution on the board are still unverified.
