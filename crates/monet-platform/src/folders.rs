//! Which program opens folders. The only place where Monet writes to the registry: under the classes of the user, after the user turned it
//! on, and what was there before comes back.

use std::path::{Path, PathBuf};

use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR},
        System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW},
        UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify},
    },
    core::{HSTRING, Result},
};

const CLASSES: &str = r"Software\Classes";
/// What Windows calls folders, and drives.
const KINDS: [&str; 2] = ["Directory", "Drive"];
const VERB: &str = "MonetFiles";
/// The value with the verb that was there before.
const BEFORE: &str = "Before";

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

/// The program that opens folders, if it is Monet.
pub fn program() -> Option<PathBuf> {
    program_in(CLASSES)
}

fn program_in(classes: &str) -> Option<PathBuf> {
    let shell = format!(r"{classes}\{}\shell", KINDS[0]);
    read(&shell, "").filter(|verb| verb == VERB)?;
    let command = read(&format!(r"{shell}\{VERB}\command"), "")?;
    Some(command.strip_prefix('"')?.split('"').next()?.into())
}

/// Folders and drives open with this program.
pub fn take(exe: &Path) -> Result<()> {
    let done = take_in(CLASSES, exe);
    if done.is_err() {
        let _ = give_back_in(CLASSES);
    }
    tell_windows();
    done
}

fn take_in(classes: &str, exe: &Path) -> Result<()> {
    for kind in KINDS {
        let shell = format!(r"{classes}\{kind}\shell");
        let verb = format!(r"{shell}\{VERB}");
        if let Some(before) = read(&shell, "").filter(|v| v != VERB) {
            write(&verb, BEFORE, &before)?;
        }
        write(&verb, "", "Open in Monet Files")?;
        write(&format!(r"{verb}\command"), "", &format!("\"{}\" --files \"%1\"", exe.display()))?;
        // Last, so that it never names something that is not there.
        write(&shell, "", VERB)?;
    }
    Ok(())
}

/// Folders open as they did before.
pub fn give_back() -> Result<()> {
    let done = give_back_in(CLASSES);
    tell_windows();
    done
}

fn give_back_in(classes: &str) -> Result<()> {
    for kind in KINDS {
        let shell = format!(r"{classes}\{kind}\shell");
        let verb = format!(r"{shell}\{VERB}");
        // Another program may have taken over since.
        if read(&shell, "").is_some_and(|v| v == VERB) {
            match read(&verb, BEFORE) {
                Some(before) => write(&shell, "", &before)?,
                // SAFETY: plain call.
                None => gone(unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(&shell), &HSTRING::new()) })?,
            }
        }
        // SAFETY: plain call. The key was made by `take`.
        gone(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&verb)) })?;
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
        give_back_in(&classes).unwrap();
        assert_eq!((read(&directory, "").as_deref(), read(&format!(r"{classes}\Drive\shell"), "")), (Some("other"), None));
        // Somebody else took over meanwhile.
        take_in(&classes, exe).unwrap();
        write(&directory, "", "third").unwrap();
        give_back_in(&classes).unwrap();
        give_back_in(&classes).unwrap();
        assert_eq!(read(&directory, "").as_deref(), Some("third"));
        // SAFETY: the key of this test.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&classes)) }.ok().unwrap();
    }
}
