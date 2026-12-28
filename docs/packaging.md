# Packaging

## Making the setup program

```powershell
.\tools\package.ps1
```

It builds the release and writes `target\Monet-Setup.exe`, one file of about 12 MB. That is `monet.exe` with a ZIP file at its end, which holds
`monet-recovery.exe` and the licences. The program looks for such an end only when it is not called `monet.exe`. The code is in
`crates/monet-shell/src/setup/`: `engine.rs` does the work, `mod.rs` is the window.

The runtime of Visual C++ is inside of both programs (`.cargo/config.toml`), so nothing else has to be installed.

There is no code signing. Windows therefore warns before it runs a downloaded copy (SmartScreen).

## What installing does

- Files go to `%LOCALAPPDATA%\Programs\Monet`. No administrator rights, and only for this user.
- Shortcuts "Monet", "Monet Files" and "Remove Monet" in the Start menu.
- Optionally a shortcut in the Startup folder. **Settings > Recovery and about > Start with Windows** is the same.
- With **Replace File Explorer with Monet Files**, which is on at first, entries in the registry of the user ([file-manager.md](file-manager.md)). An update keeps
  what was chosen before.
- Nothing else is written to the registry. So Monet is not in the list of installed apps of Windows, and is removed from the Start menu instead.

Running a newer setup program updates: it asks a running Monet to end, writes the new files beside the old ones, and only then puts them in their place. When that
fails the old version stays. A window of Monet Files that is still open goes on with the old program.

## What removing does

"Remove Monet", or `monet.exe --uninstall`: ends Monet, brings back the Windows taskbar, the icons of Explorer and the wallpaper from before, and removes
the shortcuts, the entries for folders (only when they lead to this copy) and the files that were installed. Shortcuts of the same name that lead to something else, and other files in the folder, stay.
The settings (`%LOCALAPPDATA%\Monet`) stay as well, unless the switch for them is on. Then they go to the Recycle Bin.

## Without installing

Copy `target\release\monet.exe` and `target\release\monet-recovery.exe` into one folder and start `monet.exe`. If you pass them on, add
`assets\fonts\GoogleSansFlex-OFL.txt`, `assets\fonts\MaterialSymbols-LICENSE.txt`, `assets\models\U2Net-LICENSE.txt` and [third-party-licenses.md](third-party-licenses.md).

## For tests

`MONET_SETUP=<folder>` puts the program, the Start menu and the Startup folder into that folder. Set `MONET_HOME` as well.

## Release on GitHub

Set `version` in `Cargo.toml`, write `docs/releases/<tag>.md`, then push a tag such as `v0.1.0-beta.1`. `.github/workflows/release.yml` tests, builds and publishes it. A tag with a
hyphen becomes a pre-release. Files built on a computer of a developer hold its paths, so publish only those from the workflow.
