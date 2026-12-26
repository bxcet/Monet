# Contributing

1. Read [docs/architecture.md](docs/architecture.md) and the rules in [CLAUDE.md](CLAUDE.md). They
   apply to people too.
2. Before a change is done, run the four commands in [docs/building.md](docs/building.md#checks).
3. Add a test for new logic. See [docs/testing.md](docs/testing.md).
4. Test with a throw-away `MONET_HOME` (`tools/dev.ps1` does this). Test taskbar replacement only
   when you know the [recovery steps](docs/recovery.md).
5. Update the docs your change makes wrong. Add a line to [CHANGELOG.md](CHANGELOG.md).

Formatting: `rustfmt.toml` (width 140). New dependencies need a reason in
[docs/dependencies.md](docs/dependencies.md).

Licence: the workspace is `MIT OR Apache-2.0`.
