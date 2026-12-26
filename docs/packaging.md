# Packaging

There is no installer, uninstaller, code signing, autostart or update mechanism.

## To run a build on another folder or computer

Copy into one folder:

- `target\release\monet.exe`
- `target\release\monet-recovery.exe`
- If you pass it on: `assets\fonts\GoogleSansFlex-OFL.txt`, `assets\fonts\MaterialSymbols-LICENSE.txt`
  and the dependency licences ([third-party-licenses.md](third-party-licenses.md)).

Fonts are inside `monet.exe`. Whether the Visual C++ runtime must be installed on the target computer
has not been checked.

## To remove

1. Quit Monet (`monet.exe --quit`).
2. Run `monet-recovery.exe --status` and check that no saved state remains.
3. Delete the folder and `%LOCALAPPDATA%\Monet`.
