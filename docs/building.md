# Building

## Needs

- Windows 11 x64.
- Rust 1.97 or later with the MSVC toolchain (and the Visual Studio build tools it requires).
- Nothing else. Fonts are in the repository.

## Build

```powershell
cargo build --release
```

Outputs `target\release\monet.exe` and `target\release\monet-recovery.exe`. Keep them together.

| Profile | Use |
|---|---|
| `dev` | `opt-level = 1` |
| `fast` | Release with no LTO, incremental |
| `release` | Fat LTO, one codegen unit, `panic = "abort"`, stripped |

## Checks

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --release --locked
```

## Run while developing

`tools/dev.ps1`: see [CLAUDE.md](../CLAUDE.md#tools). `benchmarks/` is not part of the workspace.
