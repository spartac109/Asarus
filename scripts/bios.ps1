$ErrorActionPreference = "Stop"
$bin = Join-Path (rustc --print sysroot) "lib/rustlib/x86_64-pc-windows-msvc/bin"
$nasm = "target/tools/nasm-2.16.03/nasm.exe"
if (!(Test-Path $nasm)) { $nasm = "nasm" }
foreach ($part in @("mbr","bridge")) {
    & $nasm -f bin "legacy/$part.asm" -o "target/$part.bin"
    if ($LASTEXITCODE) { throw "NASM $part" }
}
$env:CARGO_TARGET_I686_UNKNOWN_LINUX_GNU_LINKER = Join-Path $bin "rust-lld.exe"
$env:CARGO_TARGET_I686_UNKNOWN_LINUX_GNU_RUSTFLAGS = "-C panic=abort -C relocation-model=static -C linker-flavor=ld.lld -C link-arg=-Tlegacy/layout.ld -C link-arg=--gc-sections -C link-arg=--static -C opt-level=s"
cargo build --offline --target i686-unknown-linux-gnu --release -p asarus-bios
if ($LASTEXITCODE) { throw "Legacy Rust build failed" }
& (Join-Path $bin "llvm-objcopy.exe") -O binary target/i686-unknown-linux-gnu/release/asarus-bios target/bios.bin
if ($LASTEXITCODE) { throw "objcopy" }
Get-Item target/bios.bin
