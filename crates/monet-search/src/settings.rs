//! Documented `ms-settings:` pages.

pub struct Setting {
    pub name: &'static str,
    pub keywords: &'static str,
    pub uri: &'static str,
}

macro_rules! settings {
    ($($name:literal, $uri:literal, $keywords:literal;)*) => {
        pub const WINDOWS_SETTINGS: &[Setting] = &[$(Setting {
            name: $name,
            keywords: $keywords,
            uri: concat!("ms-settings:", $uri),
        }),*];
    };
}

#[rustfmt::skip]
settings! {
    "Display", "display", "screen monitor resolution scale brightness hdr";
    "Night light", "nightlight", "blue light warm";
    "Advanced display", "display-advanced", "refresh rate hz";
    "Graphics", "display-advancedgraphics", "gpu performance";
    "Sound", "sound", "audio volume speakers microphone output input";
    "Volume mixer", "apps-volume", "app volume per application";
    "Notifications", "notifications", "alerts banners toasts do not disturb";
    "Focus", "quiethours", "focus assist do not disturb";
    "Power and battery", "powersleep", "sleep screen timeout energy";
    "Battery saver", "batterysaver", "power energy";
    "Storage", "storagesense", "disk space cleanup drive";
    "Multitasking", "multitasking", "snap windows alt tab virtual desktops";
    "Projecting to this PC", "project", "miracast cast wireless display";
    "Remote Desktop", "remotedesktop", "rdp";
    "Clipboard", "clipboard", "history copy paste sync";
    "About", "about", "pc name specs version edition ram processor device";
    "Bluetooth and devices", "bluetooth", "pair headphones wireless";
    "Printers and scanners", "printers", "print scan";
    "Mouse", "mousetouchpad", "pointer scroll speed buttons";
    "Touchpad", "devices-touchpad", "gestures trackpad";
    "Typing", "typing", "keyboard autocorrect spelling";
    "AutoPlay", "autoplay", "usb removable media";
    "USB", "usb", "devices notifications";
    "Camera", "camera", "webcam";
    "Network and internet", "network-status", "connection online";
    "Wi-Fi", "network-wifi", "wifi wireless internet";
    "Ethernet", "network-ethernet", "lan wired";
    "VPN", "network-vpn", "virtual private network";
    "Mobile hotspot", "network-mobilehotspot", "tethering share internet";
    "Airplane mode", "network-airplanemode", "flight radio off";
    "Proxy", "network-proxy", "server";
    "Data usage", "datausage", "metered bandwidth";
    "Background", "personalization-background", "wallpaper desktop picture";
    "Colors", "colors", "accent dark mode light theme transparency";
    "Themes", "themes", "appearance cursor sounds";
    "Lock screen", "lockscreen", "spotlight screensaver";
    "Start", "personalization-start", "start menu pinned";
    "Taskbar", "taskbar", "tray system icons autohide";
    "Fonts", "fonts", "typeface";
    "Installed apps", "appsfeatures", "uninstall programs remove";
    "Default apps", "defaultapps", "browser file associations open with";
    "Optional features", "optionalfeatures", "windows components";
    "Startup apps", "startupapps", "autostart boot login";
    "Your info", "yourinfo", "account profile picture";
    "Sign-in options", "signinoptions", "password pin windows hello fingerprint face";
    "Email and accounts", "emailandaccounts", "mail";
    "Family and other users", "otherusers", "add user child";
    "Windows Backup", "backup", "sync onedrive";
    "Date and time", "dateandtime", "clock timezone";
    "Language and region", "regionlanguage", "keyboard layout locale translation";
    "Speech", "speech", "voice recognition dictation";
    "Game Mode", "gaming-gamemode", "performance games";
    "Game Bar", "gaming-gamebar", "xbox overlay record";
    "Text size", "easeofaccess-display", "accessibility font bigger effects";
    "Magnifier", "easeofaccess-magnifier", "accessibility zoom";
    "Contrast themes", "easeofaccess-highcontrast", "accessibility high contrast";
    "Narrator", "easeofaccess-narrator", "accessibility screen reader";
    "Captions", "easeofaccess-closedcaptioning", "accessibility subtitles";
    "Accessibility keyboard", "easeofaccess-keyboard", "sticky filter toggle keys";
    "Privacy", "privacy", "permissions diagnostics";
    "Location privacy", "privacy-location", "gps permission";
    "Camera privacy", "privacy-webcam", "webcam permission";
    "Microphone privacy", "privacy-microphone", "mic permission";
    "Windows Security", "windowsdefender", "antivirus firewall defender virus";
    "Windows Update", "windowsupdate", "updates patches upgrade";
    "Troubleshoot", "troubleshoot", "fix problems repair";
    "Recovery", "recovery", "reset reinstall advanced startup";
    "Activation", "activation", "product key license";
    "For developers", "developers", "developer mode terminal sideload";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_are_unique() {
        let mut names: Vec<_> = WINDOWS_SETTINGS.iter().map(|s| s.name).collect();
        let mut uris: Vec<_> = WINDOWS_SETTINGS.iter().map(|s| s.uri).collect();
        for list in [&mut names, &mut uris] {
            list.sort_unstable();
            list.dedup();
            assert_eq!(list.len(), WINDOWS_SETTINGS.len());
        }
    }
}
