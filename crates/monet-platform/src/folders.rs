//! Which program opens folders, and Win + E. The only place where Monet writes to the registry: under the classes of the user, after the user turned it
//! on, and what was there before comes back.

use std::path::{Path, PathBuf};

use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR},
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegDeleteKeyValueW, RegDeleteKeyW, RegDeleteTreeW,
            RegGetValueW, RegOpenKeyExW, RegQueryInfoKeyW, RegSetKeyValueW,
        },
        UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify},
    },
    core::{HSTRING, Result},
};

const VERB: &str = "MonetFiles";
/// What Windows opens, the verb for it, and what Monet Files is started with. Folders and drives, the Recycle Bin and This PC get a verb of
/// their own as the default. The last one is what Win + E and the button of File Explorer use, whose verb has a fixed name.
const ENTRIES: [(&str, &str, &str); 5] = [
    ("Directory", VERB, " \"%1\""),
    ("Drive", VERB, " \"%1\""),
    (r"CLSID\{645FF040-5081-101B-9F08-00AA002F954E}", VERB, " ::bin"),
    (r"CLSID\{20D04FE0-3AEA-1069-A2D8-08002B30309D}", VERB, ""),
    (r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}", "opennewwindow", ""),
];
/// The value with what was there before.
const BEFORE: &str = "Before";

fn classes() -> &'static str {
    // The setup program is tried in a folder for tests, which must not change what folders open with.
    if std::env::var_os("MONET_SETUP").is_some() { r"Software\MonetSetupTest" } else { r"Software\Classes" }
}

fn read(key: &str, name: &str) -> Option<String> {
    let mut text = [0u16; 2048];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: `size` is the size of the buffer. Windows ends the text with a zero.
    let found = unsafe {
        let buffer = Some(text.as_mut_ptr().cast());
        RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_SZ, None, buffer, Some(&mut size))
    };
    found.ok().ok()?;
    let text = String::from_utf16_lossy(&text[..(size as usize / 2).saturating_sub(1)]);
    (!text.is_empty()).then_some(text)
}

fn write(key: &str, name: &str, text: &str) -> Result<()> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let size = size_of_val(&wide[..]) as u32;
    // SAFETY: `size` is the size of the text with its zero.
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), REG_SZ.0, Some(wide.as_ptr().cast()), size) }
        .ok()
}

/// What is not there needs no removing.
fn gone(result: WIN32_ERROR) -> Result<()> {
    if result == ERROR_FILE_NOT_FOUND { Ok(()) } else { result.ok() }
}

fn tell_windows() {
    // SAFETY: plain call without data.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// Removes a key and those above it, as long as nothing is in them.
fn prune(classes: &str, key: &str) {
    let mut key = key;
    while key.len() > classes.len() {
        let name = HSTRING::from(key);
        let (mut keys, mut values, mut handle) = (0, 0, HKEY::default());
        // SAFETY: the handle is closed after its only use; the numbers outlive the call.
        let empty = unsafe {
            RegOpenKeyExW(HKEY_CURRENT_USER, &name, None, KEY_READ, &mut handle).is_ok() && {
                let (keys, values) = (Some(&raw mut keys), Some(&raw mut values));
                let known = RegQueryInfoKeyW(handle, None, None, None, keys, None, None, values, None, None, None, None);
                let _ = RegCloseKey(handle);
                known.is_ok()
            }
        } && (keys, values) == (0, 0);
        // SAFETY: plain call.
        if !empty || unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &name) }.is_err() {
            return;
        }
        key = key.rsplit_once('\\').map_or("", |k| k.0);
    }
}

/// The program that opens folders, if it is Monet.
pub fn program() -> Option<PathBuf> {
    program_in(classes())
}

fn program_in(classes: &str) -> Option<PathBuf> {
    let shell = format!(r"{classes}\{}\shell", ENTRIES[0].0);
    read(&shell, "").filter(|verb| verb == VERB)?;
    let command = read(&format!(r"{shell}\{VERB}\command"), "")?;
    Some(command.strip_prefix('"')?.split('"').next()?.into())
}

/// Everything that opens in File Explorer opens with this program.
pub fn take(exe: &Path) -> Result<()> {
    let done = take_in(classes(), exe);
    if done.is_err() {
        let _ = give_back_in(classes());
    }
    tell_windows();
    done
}

fn take_in(classes: &str, exe: &Path) -> Result<()> {
    for (kind, verb, with) in ENTRIES {
        let shell = format!(r"{classes}\{kind}\shell");
        let own = format!(r"{shell}\{verb}");
        let command = format!(r"{own}\command");
        let before = if verb == VERB { read(&shell, "").filter(|v| v != VERB) } else { read(&command, "").filter(|c| !is_ours(c)) };
        if let Some(before) = before {
            write(&own, BEFORE, &before)?;
        }
        write(&command, "", &format!("\"{}\" --files{with}", exe.display()))?;
        if verb == VERB {
            write(&own, "", "Open in Monet Files")?;
            // Last, so that it never names something that is not there.
            write(&shell, "", VERB)?;
        } else {
            // Without this Windows goes on with the object of File Explorer.
            write(&command, "DelegateExecute", "")?;
        }
    }
    Ok(())
}

fn is_ours(command: &str) -> bool {
    command.ends_with(" --files")
}

/// Everything opens as it did before.
pub fn give_back() -> Result<()> {
    let done = give_back_in(classes());
    tell_windows();
    done
}

fn give_back_in(classes: &str) -> Result<()> {
    for (kind, verb, _) in ENTRIES {
        let shell = format!(r"{classes}\{kind}\shell");
        let own = format!(r"{shell}\{verb}");
        let before = read(&own, BEFORE);
        if verb != VERB {
            let command = format!(r"{own}\command");
            // Another program may have taken over since.
            if read(&command, "").is_none_or(|c| !is_ours(&c)) {
                continue;
            }
            if let Some(before) = before {
                write(&command, "", &before)?;
                // SAFETY: plain call.
                gone(unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(&own), &HSTRING::from(BEFORE)) })?;
                continue;
            }
        } else if read(&shell, "").is_some_and(|v| v == VERB) {
            match before {
                Some(before) => write(&shell, "", &before)?,
                // SAFETY: plain call.
                None => gone(unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(&shell), &HSTRING::new()) })?,
            }
        }
        // SAFETY: plain call. The key was made by `take`.
        gone(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&own)) })?;
        prune(classes, &shell);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_taken_and_given_back() {
        // Beside the real classes, where nothing looks.
        let classes = format!(r"Software\MonetTest{}", std::process::id());
        let directory = format!(r"{classes}\Directory\shell");
        let exe = Path::new(r"C:\Some where\monet.exe");
        assert_eq!(program_in(&classes), None);
        write(&directory, "", "other").unwrap();
        take_in(&classes, exe).unwrap();
        // Twice does not forget what was there before.
        take_in(&classes, exe).unwrap();
        assert_eq!(program_in(&classes).as_deref(), Some(exe));
        let command = read(&format!(r"{classes}\Drive\shell\MonetFiles\command"), "");
        assert_eq!(command.as_deref(), Some(r#""C:\Some where\monet.exe" --files "%1""#));
        let explorer = format!(r"{classes}\CLSID\{{52205fd8-5dfb-447d-801a-d0b52f2e83e1}}\shell\opennewwindow\command");
        assert_eq!(read(&explorer, "").as_deref(), Some(r#""C:\Some where\monet.exe" --files"#));
        give_back_in(&classes).unwrap();
        assert_eq!(read(&explorer, ""), None);
        // Nothing is left but what was there.
        // SAFETY: plain calls; deleting works only with keys that are there.
        assert!(unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(format!(r"{classes}\CLSID"))) }.is_err());
        assert_eq!((read(&directory, "").as_deref(), read(&format!(r"{classes}\Drive\shell"), "")), (Some("other"), None));
        // Somebody else took over meanwhile, and for Win + E somebody was there first.
        write(&explorer, "", "first.exe").unwrap();
        take_in(&classes, exe).unwrap();
        take_in(&classes, exe).unwrap();
        write(&directory, "", "third").unwrap();
        give_back_in(&classes).unwrap();
        give_back_in(&classes).unwrap();
        assert_eq!((read(&directory, "").as_deref(), read(&explorer, "").as_deref()), (Some("third"), Some("first.exe")));
        // SAFETY: the key of this test.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&classes)) }.ok().unwrap();
    }
}
