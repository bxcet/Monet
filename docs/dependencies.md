# Dependencies

Direct third-party dependencies, from the crate manifests, `cargo tree` and `cargo metadata`.
Versions are those in `Cargo.lock`.

| Crate | Version | Licence | Used by | Why |
|---|---|---|---|---|
| `windows` | 0.62.2 | MIT OR Apache-2.0 | all except material, search | Win32 and WinRT bindings |
| `windows-core` | 0.62.2 | MIT OR Apache-2.0 | all except material, search | COM interface and runtime types |
| `windows-collections` | 0.3.2 | MIT OR Apache-2.0 | platform | Lists of property names for the Bluetooth device watcher |
| `windows-numerics` | 0.3.1 | MIT OR Apache-2.0 | ui | Vector and matrix types for Direct2D |
| `accesskit` | 0.25.2 | MIT OR Apache-2.0 | ui | Accessibility tree |
| `accesskit_windows` | 0.35.3 | MIT OR Apache-2.0 | ui | Exposes that tree to Windows |
| `material-colors` | 0.5.0 (`quantize`) | MIT OR Apache-2.0 | material | Material colour utilities: schemes, seed from image |
| `nucleo-matcher` | 0.3.1 | MPL-2.0 | search | Fuzzy matching |
| `serde` | 1.0.230 (`derive`) | MIT OR Apache-2.0 | material, prayer, shell | Configuration types |
| `serde_json` | 1.0.157 | MIT OR Apache-2.0 | weather, platform, music, shell | Replies of the services on the internet, usage reports of Claude and Codex |
| `zip` | 9.10.1 (`deflate-flate2-zlib-rs`) | MIT | platform, shell | Making ZIP files, and reading the one in the setup program. The copy engine of Windows refuses to write into them |
| `toml` | 1.2.3 | MIT OR Apache-2.0 | shell | Configuration files |

`windows` is kept at 0.62 because `accesskit_windows` uses it, so only one copy is compiled.

`monet-media` also enables extra `windows` features as a dev-dependency for its example.

The normal and build dependency graph for `x86_64-pc-windows-msvc` has 54 third-party crates. See
[third-party-licenses.md](third-party-licenses.md). `benchmarks/` is outside the workspace and has
its own lock files.
