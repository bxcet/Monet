//! Generated names for the subset icon font. Add a line, then run `tools/fonts.py`.

macro_rules! icons {
    ($($name:ident = $ch:literal,)*) => {
        #[allow(non_upper_case_globals)]
        impl Icon { $(pub const $name: Icon = Icon($ch);)* }
    };
}

/// A Material Symbols Rounded glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Icon(pub char);

#[rustfmt::skip]
icons! {
    AC_UNIT = '\u{eb3b}', // ac_unit
    ACCESSIBILITY_NEW = '\u{e92c}', // accessibility_new
    ACCOUNT_CIRCLE = '\u{f20b}', // account_circle
    ADD = '\u{e145}', // add
    ADMIN_PANEL_SETTINGS = '\u{ef3d}', // admin_panel_settings
    ALBUM = '\u{e019}', // album
    ANIMATION = '\u{e71c}', // animation
    APP_REGISTRATION = '\u{ef40}', // app_registration
    APPS = '\u{e5c3}', // apps
    ARROW_BACK = '\u{e5c4}', // arrow_back
    ARROW_FORWARD = '\u{e5c8}', // arrow_forward
    AUTO_AWESOME = '\u{e65f}', // auto_awesome
    BACKSPACE = '\u{e14a}', // backspace
    BATTERY_FULL = '\u{e1a5}', // battery_full
    BEDTIME = '\u{f159}', // bedtime
    BLUETOOTH = '\u{e1a7}', // bluetooth
    BOLT = '\u{ea0b}', // bolt
    BOTTOM_NAVIGATION = '\u{e98c}', // bottom_navigation
    BRIGHTNESS_AUTO = '\u{e1ab}', // brightness_auto
    CALCULATE = '\u{ea5f}', // calculate
    CALENDAR_MONTH = '\u{ebcc}', // calendar_month
    CALENDAR_TODAY = '\u{e935}', // calendar_today
    CANCEL = '\u{e888}', // cancel
    CAST = '\u{e307}', // cast
    CHECK = '\u{e668}', // check
    CHEVRON_LEFT = '\u{e5cb}', // chevron_left
    CHEVRON_RIGHT = '\u{e5cc}', // chevron_right
    CLOSE = '\u{e5cd}', // close
    CODE = '\u{e86f}', // code
    COLORIZE = '\u{e3b8}', // colorize
    COMPUTER = '\u{e31e}', // computer
    CONTENT_COPY = '\u{e14d}', // content_copy
    CONTRAST = '\u{eb37}', // contrast
    CROP_SQUARE = '\u{e3c6}', // crop_square
    DARK_MODE = '\u{e51c}', // dark_mode
    DELETE = '\u{e92e}', // delete
    DESCRIPTION = '\u{e873}', // description
    DESKTOP_WINDOWS = '\u{e30c}', // desktop_windows
    DO_NOT_DISTURB_ON = '\u{f08f}', // do_not_disturb_on
    DOCK_TO_BOTTOM = '\u{f7e6}', // dock_to_bottom
    DRAG_INDICATOR = '\u{e945}', // drag_indicator
    EDIT = '\u{f097}', // edit
    EQUALIZER = '\u{e01d}', // equalizer
    ERROR = '\u{f8b6}', // error
    EXIT_TO_APP = '\u{e879}', // exit_to_app
    EXPAND_LESS = '\u{e5ce}', // expand_less
    EXPAND_MORE = '\u{e5cf}', // expand_more
    FAVORITE = '\u{e87e}', // favorite
    FOLDER = '\u{e2c7}', // folder
    FOLDER_OPEN = '\u{e2c8}', // folder_open
    FORMAT_PAINT = '\u{e243}', // format_paint
    GRAPHIC_EQ = '\u{e1b8}', // graphic_eq
    GRID_VIEW = '\u{e9b0}', // grid_view
    HEADPHONES = '\u{f01f}', // headphones
    HEALTH_AND_SAFETY = '\u{e1d5}', // health_and_safety
    HELP = '\u{e8fd}', // help
    HISTORY = '\u{e8b3}', // history
    HOME = '\u{e9b2}', // home
    IMAGE = '\u{e3f4}', // image
    INFO = '\u{e88e}', // info
    KEEP = '\u{f027}', // keep
    KEEP_OFF = '\u{e6f9}', // keep_off
    KEYBOARD = '\u{e312}', // keyboard
    KEYBOARD_ARROW_DOWN = '\u{e313}', // keyboard_arrow_down
    KEYBOARD_ARROW_UP = '\u{e316}', // keyboard_arrow_up
    LANGUAGE = '\u{ea07}', // language
    LAUNCH = '\u{e89e}', // launch
    LIGHT_MODE = '\u{e518}', // light_mode
    LOCATION_ON = '\u{f1db}', // location_on
    LOCK = '\u{e899}', // lock
    LOCK_OPEN = '\u{e898}', // lock_open
    LOGOUT = '\u{e9ba}', // logout
    MEMORY = '\u{e322}', // memory
    MEMORY_ALT = '\u{f7a3}', // memory_alt
    MIC = '\u{e31d}', // mic
    MINIMIZE = '\u{e931}', // minimize
    MODE_STANDBY = '\u{f037}', // mode_standby
    MONITOR = '\u{ef5b}', // monitor
    MONITORING = '\u{f190}', // monitoring
    MORE_HORIZ = '\u{e5d3}', // more_horiz
    MORE_VERT = '\u{e5d4}', // more_vert
    MOUSE = '\u{e323}', // mouse
    MOVIE = '\u{e404}', // movie
    MUSIC_NOTE = '\u{e405}', // music_note
    NO_SOUND = '\u{e710}', // no_sound
    NOTIFICATIONS = '\u{e7f5}', // notifications
    OPEN_IN_NEW = '\u{e89e}', // open_in_new
    PALETTE = '\u{e40a}', // palette
    PAUSE = '\u{e034}', // pause
    PERSON = '\u{f0d3}', // person
    PLAY_ARROW = '\u{e037}', // play_arrow
    POWER_SETTINGS_NEW = '\u{f8c7}', // power_settings_new
    PRINT = '\u{e8ad}', // print
    PUBLIC = '\u{e80b}', // public
    PUSH_PIN = '\u{f10d}', // push_pin
    REFRESH = '\u{e5d5}', // refresh
    REMOVE = '\u{e15b}', // remove
    REPEAT = '\u{e040}', // repeat
    REPEAT_ONE = '\u{e041}', // repeat_one
    RESTART_ALT = '\u{f053}', // restart_alt
    ROCKET_LAUNCH = '\u{eb9b}', // rocket_launch
    SCHEDULE = '\u{efd6}', // schedule
    SEARCH = '\u{ef7a}', // search
    SELECT_WINDOW = '\u{e6fa}', // select_window
    SETTINGS = '\u{e8b8}', // settings
    SHIELD = '\u{e9e0}', // shield
    SHUFFLE = '\u{e043}', // shuffle
    SIDE_NAVIGATION = '\u{e9e2}', // side_navigation
    SKIP_NEXT = '\u{e044}', // skip_next
    SKIP_PREVIOUS = '\u{e045}', // skip_previous
    SPEAKER = '\u{e32d}', // speaker
    SPEED = '\u{e9e4}', // speed
    SPORTS_ESPORTS = '\u{ea28}', // sports_esports
    STAR = '\u{f09a}', // star
    STORAGE = '\u{e1db}', // storage
    SWAP_HORIZ = '\u{e8d4}', // swap_horiz
    SYNC = '\u{e627}', // sync
    TAB_CLOSE = '\u{f745}', // tab_close
    TASK_ALT = '\u{e2e6}', // task_alt
    TERMINAL = '\u{eb8e}', // terminal
    TIMER = '\u{e425}', // timer
    TODAY = '\u{e8df}', // today
    TOGGLE_ON = '\u{e9f6}', // toggle_on
    TUNE = '\u{e429}', // tune
    UNDO = '\u{e166}', // undo
    UPDATE = '\u{e923}', // update
    VIDEOCAM = '\u{e04b}', // videocam
    VIEW_AGENDA = '\u{e8e9}', // view_agenda
    VISIBILITY = '\u{e8f4}', // visibility
    VISIBILITY_OFF = '\u{e8f5}', // visibility_off
    VOLUME_DOWN = '\u{e04d}', // volume_down
    VOLUME_MUTE = '\u{e04e}', // volume_mute
    VOLUME_OFF = '\u{e04f}', // volume_off
    VOLUME_UP = '\u{e050}', // volume_up
    VPN_KEY = '\u{e0da}', // vpn_key
    WALLPAPER = '\u{e1bc}', // wallpaper
    WARNING = '\u{f083}', // warning
    WEB_ASSET = '\u{e069}', // web_asset
    WIDGETS = '\u{e1bd}', // widgets
    WIFI = '\u{e63e}', // wifi
    WINDOW = '\u{f088}', // window
}
