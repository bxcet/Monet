# Security

## Reporting

No private reporting channel is set up yet. Do not put exploit details in a public issue; ask the
maintainer for a private contact first.

## What Monet does with privilege

- Runs as a standard user. It asks for elevation only when you choose "Run as administrator" or
  "Terminal (Admin)", through the normal Windows prompt.
- Enables `SeShutdownPrivilege` in its own token for Sleep, Hibernate, Restart and Shut down.
- Installs a low-level keyboard hook only when "Open with the Windows key" is on.
- Network access only for the weather, off by default, HTTPS to two fixed hosts. See [docs/privacy.md](docs/privacy.md).

## Trust boundaries

| Input | Handling |
|---|---|
| Everything IPC replies | Bounds-checked; a malformed reply is dropped whole |
| Media titles and artwork from other apps | Shown as text; images decoded by Windows (WIC) |
| `config.toml` | Parsed, values clamped, damaged file replaced by the last good one |
| Weather replies | At most 1 MB, no redirects, every field optional and range-checked |
| Mosque timetable (CSV) | Parsed with line-numbered errors, times range-checked |
| Window messages from other processes | Not authenticated, but none carries a pointer or an unchecked index |

Another process running as the same user can post window messages to Monet. It can open panels or
make Monet quit, which it could also do by ending the process. Message contents are treated as
untrusted: accessibility requests travel in a queue inside the process, and the topic number of the
wake message is checked.
