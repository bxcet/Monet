//! Native windows, the message loop and frame pacing.
//!
//! Window procedures only queue events. State changes and drawing happen in the main loop, so a
//! Win32 call made while handling an event can re-enter a window procedure without harm.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    path::PathBuf,
    rc::Rc,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use accesskit_windows::Adapter;
use monet_material::Scheme;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Direct2D::ID2D1DeviceContext, DirectComposition::*, Dwm::*, Dxgi::Common::*, Gdi::ScreenToClient},
        System::{
            Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL},
            LibraryLoader::GetModuleHandleW,
            Ole::{
                CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, RegisterDragDrop,
                RevokeDragDrop,
            },
            SystemServices::MODIFIERKEYS_FLAGS,
        },
        UI::{Controls::*, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{BOOL, PCWSTR, Ref, Result, implement, w},
};

use crate::{
    geom::{Point, Rect, point, rect},
    gfx::Gfx,
    ui::{Key, Memory, Motion, Ui},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Docked, always on top, never takes focus.
    Bar,
    /// Floating panel that takes focus and is always on top.
    Popup,
    /// Tooltips and similar: always on top, ignores the mouse.
    Overlay,
    /// A normal application window that draws its own title bar.
    App,
    /// Lies above the desktop and under all other windows, also when it is clicked. Takes focus. See [`Window::set_raised`].
    Ground,
    /// Lies on the desktop, under its icons, which are `icons` in `parent`. See [`desktop_layer`]. Sees no input.
    Desktop { parent: HWND, icons: HWND },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Debug)]
pub enum Event {
    PointerMove(Point),
    PointerLeave,
    PointerDown(Button, Point),
    PointerUp(Button, Point),
    /// Notches; positive is away from the user.
    Wheel(Point, f32),
    /// The system took the mouse away while a button was held.
    PointerCancel,
    Key(Key),
    Text(char),
    Activated(bool),
    Resized,
    Close,
    /// Files are dragged over the drop area at this place, or not any more.
    Drag(Option<Point>),
    Drop(Vec<PathBuf>, Point),
    /// Assistive technology asked for an action on an element.
    Accessibility(ActionRequest),
    /// Any other message the shell may care about: hot keys, timers, wake-ups, display changes.
    System {
        msg: u32,
        wparam: usize,
        lparam: isize,
    },
}

thread_local! {
    static QUEUE: RefCell<VecDeque<(isize, Event)>> = const { RefCell::new(VecDeque::new()) };
    static TICK: RefCell<Option<Rc<dyn Fn() -> Next>>> = const { RefCell::new(None) };
    static IN_MODAL_LOOP: Cell<bool> = const { Cell::new(false) };
    static MODAL: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

fn push(hwnd: HWND, event: Event) {
    QUEUE.with_borrow_mut(|q| q.push_back((hwnd.0 as isize, event)));
}

/// What the main loop does after a tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Next {
    /// Something moves: draw again on the next compositor tick.
    Animate,
    /// Sleep until a message arrives, or until the given time.
    Wait(Option<Instant>),
    Quit,
}

pub trait App: 'static {
    fn event(&mut self, window: isize, event: Event);
    /// Draws what is dirty.
    fn frame(&mut self) -> Next;
}

/// The window of the desktop and the layer with its icons in it, for [`Kind::Desktop`].
///
/// Until somebody asks, the icons and the wallpaper are one layer, and nothing can lie between them. The message that
/// makes Explorer draw them apart is not documented. Every program with moving wallpapers uses it, and so does Windows for
/// its own animations. Only the layout since Windows 11 24H2 is supported, and nothing is done when it looks different.
pub fn desktop_layer() -> Option<Kind> {
    const DRAW_APART: u32 = 0x052C;
    // SAFETY: plain queries, and a message without pointers that is given up after a second.
    unsafe {
        let parent = GetShellWindow();
        let icons = FindWindowExW(Some(parent), None, w!("SHELLDLL_DefView"), None).ok()?;
        let style = |h, bit: WINDOW_EX_STYLE| GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & bit.0 != 0;
        if parent.is_invalid() || !style(parent, WS_EX_NOREDIRECTIONBITMAP) || !style(icons, WS_EX_LAYERED) {
            return None;
        }
        let wallpaper = || FindWindowExW(Some(parent), None, w!("WorkerW"), None).is_ok();
        if !wallpaper() {
            SendMessageTimeoutW(parent, DRAW_APART, WPARAM(0xD), LPARAM(1), SMTO_ABORTIFHUNG, 1000, None);
        }
        wallpaper().then_some(Kind::Desktop { parent, icons })
    }
}

/// Runs something with a message loop of its own, such as dragging to another program, once the app is done with the
/// current event. The windows go on drawing meanwhile.
pub fn run_modal(work: impl FnOnce() + 'static) {
    MODAL.set(Some(Box::new(work)));
}

fn modal_work() {
    let Some(work) = MODAL.take() else { return };
    extern "system" fn on_timer(_: HWND, _: u32, _: usize, _: u32) {
        tick_in_modal_loop();
    }
    IN_MODAL_LOOP.set(true);
    // SAFETY: a timer of this thread, stopped below.
    let timer = unsafe { SetTimer(None, 0, 8, Some(on_timer)) };
    work();
    // SAFETY: as above.
    let _ = unsafe { KillTimer(None, timer) };
    IN_MODAL_LOOP.set(false);
}

/// Runs the message loop until the app returns `Next::Quit`.
pub fn run(app: impl App) {
    let app = Rc::new(RefCell::new(app));
    let tick: Rc<dyn Fn() -> Next> = Rc::new(move || {
        let Ok(mut app) = app.try_borrow_mut() else { return Next::Wait(None) };
        while let Some((window, event)) = QUEUE.with_borrow_mut(VecDeque::pop_front) {
            app.event(window, event);
        }
        app.frame()
    });
    TICK.set(Some(tick.clone()));
    let mut msg = MSG::default();
    loop {
        // SAFETY: standard message loop on the thread that owns the windows.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let next = tick();
        if next != Next::Quit && MODAL.with_borrow(Option::is_some) {
            modal_work();
            continue;
        }
        match next {
            Next::Quit => break,
            Next::Animate => wait_for_compositor(),
            Next::Wait(until) => {
                let ms = until.map_or(u32::MAX, |t| {
                    let left = t.saturating_duration_since(Instant::now());
                    // Round up, or the loop spins for the last fraction of a millisecond.
                    (left + Duration::from_micros(999)).as_millis().min(u128::from(u32::MAX - 1)) as u32
                });
                if QUEUE.with_borrow(VecDeque::is_empty) {
                    // SAFETY: no handles are passed.
                    unsafe { MsgWaitForMultipleObjectsEx(None, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
                }
            }
        }
    }
    TICK.set(None);
}

/// Blocks until the compositor has shown the last frame, which paces animations at the refresh rate.
///
/// `DCompositionWaitForCompositorClock` looks like the better fit, but it returns at once with
/// `STATUS_GRAPHICS_PRESENT_OCCLUDED` in some sessions and the loop then runs unpaced.
fn wait_for_compositor() {
    // SAFETY: no arguments.
    if unsafe { DwmFlush() }.is_err() {
        std::thread::sleep(Duration::from_millis(8));
    }
}

/// State that a window procedure needs while the app may be busy.
struct Shared {
    kind: Kind,
    /// Its order among the windows is being changed on purpose.
    ordering: Cell<bool>,
    tracking: Cell<bool>,
    high_surrogate: Cell<u16>,
    /// Title bar of an `App` window in client pixels, and the interactive parts in it.
    caption: RefCell<(RECT, Vec<RECT>)>,
    accessibility: RefCell<Adapter>,
    tree: RefCell<Option<TreeUpdate>>,
    tree_wanted: Cell<bool>,
}

/// Gets the files out of dragged data. The toolkit itself knows nothing about files.
pub type FileReader = fn(&IDataObject) -> Vec<PathBuf>;

struct DropState {
    hwnd: HWND,
    /// Client area in dp that takes files.
    area: Cell<Option<Rect>>,
    has_files: Cell<bool>,
    last: Cell<Option<Point>>,
    read: FileReader,
}

impl DropState {
    /// Sets what the drop would do. Files are only referred to, so that the source never deletes its own.
    fn over(&self, at: &POINTL, effect: *mut DROPEFFECT) -> Option<Point> {
        let mut p = POINT { x: at.x, y: at.y };
        // SAFETY: OLE passes a valid pointer; the window exists as long as it is registered.
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut p);
            let s = GetDpiForWindow(self.hwnd) as f32 / 96.0;
            let p = point(p.x as f32 / s, p.y as f32 / s);
            let inside = self.has_files.get() && self.area.get().is_some_and(|a| a.contains(p));
            let allowed = *effect;
            *effect = match inside {
                true if allowed.contains(DROPEFFECT_LINK) => DROPEFFECT_LINK,
                true if allowed.contains(DROPEFFECT_COPY) => DROPEFFECT_COPY,
                _ => DROPEFFECT_NONE,
            };
            (*effect != DROPEFFECT_NONE).then_some(p)
        }
    }

    fn tell(&self, now: Option<Point>) {
        if self.last.replace(now) != now {
            push(self.hwnd, Event::Drag(now));
        }
    }
}

#[implement(IDropTarget)]
struct DropTarget(Rc<DropState>);

impl IDropTarget_Impl for DropTarget_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let files = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        // SAFETY: asks only whether the format is there.
        self.0.has_files.set(data.as_ref().is_some_and(|d| unsafe { d.QueryGetData(&files) }.is_ok()));
        self.0.tell(self.0.over(at, effect));
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.0.tell(self.0.over(at, effect));
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.0.tell(None);
        Ok(())
    }

    fn Drop(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let over = self.0.over(at, effect);
        self.0.tell(None);
        if let (Some(p), Some(data)) = (over, data.as_ref()) {
            // Now, because the source may take its data back as soon as this returns.
            push(self.0.hwnd, Event::Drop((self.0.read)(data), p));
        }
        Ok(())
    }
}

struct Activation<'a>(&'a Shared);

impl ActivationHandler for Activation<'_> {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.0.tree_wanted.set(true);
        self.0.tree.borrow().clone()
    }
}

struct Actions(isize);

impl ActionHandler for Actions {
    fn do_action(&mut self, request: ActionRequest) {
        // May run on another thread. The message only says that there is something to fetch: other
        // programs can post messages too, so none may carry a pointer.
        ACTIONS.lock().unwrap_or_else(PoisonError::into_inner).push((self.0, request));
        // SAFETY: posting to a window that is gone fails harmlessly.
        unsafe {
            let _ = PostMessageW(Some(HWND(self.0 as _)), WM_ACCESSIBILITY_ACTION, WPARAM(0), LPARAM(0));
        }
    }
}

const WM_ACCESSIBILITY_ACTION: u32 = WM_USER + 1;
static ACTIONS: Mutex<Vec<(isize, ActionRequest)>> = Mutex::new(Vec::new());
const MODAL_TIMER: usize = 0xA11;

pub struct Window {
    hwnd: HWND,
    shared: Box<Shared>,
    target: Option<IDCompositionTarget>,
    visual: Option<IDCompositionVisual2>,
    /// Holds the pictures of somebody else and `visual` before them.
    both: Option<IDCompositionVisual2>,
    surface: Option<IDCompositionSurface>,
    size: (u32, u32),
    pub mem: Memory,
    pub dirty: bool,
    last_frame: Instant,
    drop: Option<Rc<DropState>>,
    icons: Vec<HICON>,
}

impl Window {
    /// `area` is in physical screen pixels. The window starts hidden.
    pub fn new(gfx: &Gfx, kind: Kind, class: PCWSTR, title: &str, area: RECT) -> Result<Self> {
        let (style, ex) = match kind {
            Kind::Bar => (WS_POPUP, WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE),
            Kind::Popup => (WS_POPUP, WS_EX_TOOLWINDOW | WS_EX_TOPMOST),
            Kind::Overlay => (WS_POPUP, WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED),
            Kind::App => (WS_OVERLAPPEDWINDOW, WS_EX_APPWINDOW),
            Kind::Ground => (WS_POPUP, WS_EX_TOOLWINDOW),
            Kind::Desktop { .. } => (WS_POPUP, WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED),
        };
        let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
        // SAFETY: strings are null-terminated and outlive the calls. `Shared` is boxed, so its
        // address stays valid until the window is destroyed in `Drop`.
        unsafe {
            let instance = GetModuleHandleW(None)?.into();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: class,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            // Fails harmlessly when the class is registered already.
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                ex | WS_EX_NOREDIRECTIONBITMAP,
                class,
                PCWSTR(title.as_ptr()),
                style,
                area.left,
                area.top,
                area.right - area.left,
                area.bottom - area.top,
                None,
                None,
                Some(instance),
                None,
            )?;
            let shared = Box::new(Shared {
                kind,
                ordering: Cell::new(false),
                tracking: Cell::new(false),
                high_surrogate: Cell::new(0),
                caption: Default::default(),
                accessibility: RefCell::new(Adapter::new(hwnd, false, Actions(hwnd.0 as isize))),
                tree: RefCell::new(None),
                tree_wanted: Cell::new(false),
            });
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, &raw const *shared as isize);
            if kind == Kind::App {
                // Makes Windows ask for the client area again, now that the procedure knows the kind.
                // Windows only rounds windows by itself that have the frame it knows.
                let round = DWMWCP_ROUND;
                let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const round).cast(), 4);
                SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE)?;
            } else {
                // Panels animate themselves; the system fade would play on top.
                let off = BOOL(1);
                let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, (&raw const off).cast(), 4);
            }
            let mut window = Self {
                hwnd,
                shared,
                target: None,
                visual: None,
                both: None,
                surface: None,
                size: (0, 0),
                mem: Memory::default(),
                dirty: true,
                last_frame: Instant::now(),
                drop: None,
                icons: vec![],
            };
            // From here on an error takes the window down with it.
            if let Kind::Desktop { parent, icons } = kind {
                SetWindowLongPtrW(hwnd, GWL_STYLE, WS_CHILD.0 as isize);
                SetParent(hwnd, Some(parent))?;
                // A child counts from the corner of its parent, which with more displays need not be that of the screen.
                let mut origin = POINT { x: area.left, y: area.top };
                let _ = ScreenToClient(parent, &mut origin);
                SetWindowPos(hwnd, Some(icons), origin.x, origin.y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE)?;
            }
            window.attach(gfx)?;
            Ok(window)
        }
    }

    /// Connects the window to the graphics device. Called again after the device was lost.
    pub fn attach(&mut self, gfx: &Gfx) -> Result<()> {
        // A window can have one target only, so the old one goes first.
        (self.surface, self.both, self.visual, self.target) = (None, None, None, None);
        // SAFETY: valid window handle, UI thread.
        unsafe {
            let target = gfx.dcomp.CreateTargetForHwnd(self.hwnd, true)?;
            let visual = gfx.dcomp.CreateVisual()?;
            target.SetRoot(&visual)?;
            (self.target, self.visual) = (Some(target), Some(visual));
        }
        self.size = (0, 0);
        self.dirty = true;
        Ok(())
    }

    /// Shows the pictures of a swap chain behind what is drawn. `at` is its corner in pixels of the window.
    pub fn set_behind(&mut self, gfx: &Gfx, swap_chain: HANDLE, at: (f32, f32)) -> Result<()> {
        let (Some(target), Some(visual)) = (&self.target, &self.visual) else { return Ok(()) };
        // SAFETY: the compositor keeps what the handle stands for.
        unsafe {
            let (both, behind) = (gfx.dcomp.CreateVisual()?, gfx.dcomp.CreateVisual()?);
            behind.SetContent(&gfx.dcomp.CreateSurfaceFromHandle(swap_chain)?)?;
            behind.SetOffsetX2(at.0)?;
            behind.SetOffsetY2(at.1)?;
            // First, because a visual can have one place only.
            target.SetRoot(&both)?;
            if let Some(old) = &self.both {
                old.RemoveAllVisuals()?;
            }
            both.AddVisual(&behind, false, None)?;
            both.AddVisual(visual, true, &behind)?;
            self.both = Some(both);
        }
        gfx.commit()
    }

    /// Moves what is drawn down by so many pixels, without drawing it again. What leaves the window is cut off.
    pub fn slide(&self, gfx: &Gfx, down: f32) {
        // SAFETY: plain call on a visual of this thread. It is visible in the next frame of the compositor.
        if let Some(visual) = &self.visual
            && unsafe { visual.SetOffsetY2(down) }.is_ok()
        {
            let _ = gfx.commit();
        }
    }

    pub fn id(&self) -> isize {
        self.hwnd.0 as isize
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// Physical pixels per dp.
    pub fn scale(&self) -> f32 {
        // SAFETY: plain query.
        unsafe { GetDpiForWindow(self.hwnd) as f32 / 96.0 }
    }

    /// Client area in dp.
    pub fn bounds(&self) -> Rect {
        let (px, s) = (self.client_px(), self.scale());
        rect(0.0, 0.0, px.0 as f32 / s, px.1 as f32 / s)
    }

    fn client_px(&self) -> (u32, u32) {
        let mut r = RECT::default();
        // SAFETY: plain query.
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        ((r.right - r.left).max(0) as u32, (r.bottom - r.top).max(0) as u32)
    }

    /// For the taskbar and the switcher.
    pub fn set_title(&self, title: &str) {
        let wide: Vec<u16> = title.encode_utf16().chain([0]).collect();
        // SAFETY: the text is null-terminated and copied by the call.
        let _ = unsafe { SetWindowTextW(self.hwnd, PCWSTR(wide.as_ptr())) };
    }

    /// The picture in the taskbar and the switcher, as PNG files of 64 and 24 pixels.
    pub fn set_icon(&mut self, large: &[u8], small: &[u8]) {
        for (which, png, size) in [(ICON_BIG, large, 64), (ICON_SMALL, small, 24)] {
            // SAFETY: the bytes are copied, and the window is gone before the icon is destroyed.
            unsafe {
                if let Ok(icon) = CreateIconFromResourceEx(png, true, 0x0003_0000, size, size, LR_DEFAULTCOLOR) {
                    SendMessageW(self.hwnd, WM_SETICON, Some(WPARAM(which as usize)), Some(LPARAM(icon.0 as isize)));
                    self.icons.push(icon);
                }
            }
        }
    }

    /// Position on the screen in physical pixels.
    pub fn area(&self) -> RECT {
        let mut r = RECT::default();
        // SAFETY: plain query.
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut r);
        }
        r
    }

    /// Moves without activating or changing the z-order.
    pub fn set_area(&mut self, area: RECT) {
        // SAFETY: plain call.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                area.left,
                area.top,
                area.right - area.left,
                area.bottom - area.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        self.dirty = true;
    }

    pub fn show(&self, activate: bool) {
        // SAFETY: plain calls.
        unsafe {
            if activate {
                // Windows lets only the process with the last input event take the focus. That is not
                // Monet when a screen reader or another program asked, so it sends itself an event
                // that does nothing.
                let nothing = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
                SendInput(&[nothing], size_of::<INPUT>() as i32);
            }
            let _ = ShowWindow(self.hwnd, if activate { SW_SHOW } else { SW_SHOWNOACTIVATE });
            if activate {
                let _ = SetForegroundWindow(self.hwnd);
                let _ = SetFocus(Some(self.hwnd));
            }
        }
    }

    /// Puts a window of `Kind::Ground` above everything, for as long as the desktop itself is above the others, or back to the
    /// bottom. `behind` is a window under which it has to be then.
    pub fn set_raised(&self, on: bool, behind: Option<HWND>) {
        self.shared.ordering.set(true);
        const STILL: SET_WINDOW_POS_FLAGS = SET_WINDOW_POS_FLAGS(SWP_NOMOVE.0 | SWP_NOSIZE.0 | SWP_NOACTIVATE.0 | SWP_NOOWNERZORDER.0);
        // SAFETY: plain calls.
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(if on { HWND_TOPMOST } else { HWND_NOTOPMOST }), 0, 0, 0, 0, STILL);
            if let Some(place) = behind.or((!on).then_some(HWND_BOTTOM)) {
                let _ = SetWindowPos(self.hwnd, Some(place), 0, 0, 0, 0, STILL);
            }
        }
        self.shared.ordering.set(false);
    }

    pub fn hide(&self) {
        // SAFETY: plain call.
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    /// Explorer takes the windows on its desktop with it when it ends.
    pub fn is_gone(&self) -> bool {
        // SAFETY: plain query.
        unsafe { !IsWindow(Some(self.hwnd)).as_bool() }
    }

    pub fn is_visible(&self) -> bool {
        // SAFETY: plain query.
        unsafe { IsWindowVisible(self.hwnd).as_bool() && !IsIconic(self.hwnd).as_bool() }
    }

    /// The part of the window that takes dragged files, in dp. The thread needs OLE.
    pub fn set_drop_area(&mut self, area: Option<Rect>, read: FileReader) {
        if self.drop.is_none() && area.is_some() {
            let state = DropState { hwnd: self.hwnd, area: Cell::new(None), has_files: Cell::new(false), last: Cell::new(None), read };
            let state = Rc::new(state);
            let target: IDropTarget = DropTarget(state.clone()).into();
            // SAFETY: called on the thread of the window and given back in `Drop`.
            if unsafe { RegisterDragDrop(self.hwnd, &target) }.is_ok() {
                self.drop = Some(state);
            }
        }
        if let Some(state) = &self.drop {
            state.area.set(area);
        }
    }

    /// Feeds an input event to the interaction state.
    pub fn input(&mut self, event: Event) {
        self.dirty |= self.mem.input(event);
    }

    /// Runs the view once. Handles the queued input and presents the result.
    pub fn draw(&mut self, gfx: &Gfx, scheme: &Scheme, motion: Motion, view: impl FnOnce(&mut Ui)) -> Result<()> {
        let result = self.try_draw(gfx, scheme, motion, view);
        if result.is_err() {
            // An error that stays must not become a loop at the refresh rate.
            self.dirty = false;
            self.mem.wake = Some(Instant::now() + Duration::from_secs(1));
        }
        result
    }

    fn try_draw(&mut self, gfx: &Gfx, scheme: &Scheme, motion: Motion, view: impl FnOnce(&mut Ui)) -> Result<()> {
        let px = self.client_px();
        if px.0 == 0 || px.1 == 0 {
            self.dirty = false;
            return Ok(());
        }
        let now = Instant::now();
        // After a pause the first frame of an animation starts from rest instead of jumping ahead.
        let dt = if self.mem.animating { (now - self.last_frame).as_secs_f32().min(0.1) } else { 0.0 };
        self.last_frame = now;
        let (scale, bounds) = (self.scale(), self.bounds());
        // SAFETY: Direct2D calls between BeginDraw and EndDraw on the UI thread.
        unsafe {
            if self.size != px || self.surface.is_none() {
                let surface = gfx.dcomp.CreateSurface(px.0, px.1, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
                if let Some(visual) = &self.visual {
                    visual.SetContent(&surface)?;
                }
                (self.surface, self.size) = (Some(surface), px);
            }
            let Some(surface) = self.surface.clone() else { return Ok(()) };
            let mut offset = POINT::default();
            let dc: ID2D1DeviceContext = surface.BeginDraw(None, &mut offset)?;
            self.mem.accessible = self.shared.tree_wanted.get();
            let mut ui = Ui::begin(gfx, dc, scheme, &mut self.mem, bounds, scale, (offset.x, offset.y), dt, now, motion);
            view(&mut ui);
            ui.end();
            surface.EndDraw()?;
        }
        gfx.commit()?;
        self.dirty = self.mem.finish_frame();
        if self.mem.accessible {
            let tree = self.mem.accessibility_tree(scale);
            let events = self.shared.accessibility.borrow_mut().update_if_active(|| tree.clone());
            self.shared.tree.replace(Some(tree));
            if let Some(events) = events {
                events.raise();
            }
        } else if self.shared.tree_wanted.get() {
            self.dirty = true;
        }
        if self.shared.kind == Kind::App {
            let to_px = |r: Rect| RECT {
                left: (r.x * scale) as i32,
                top: (r.y * scale) as i32,
                right: (r.right() * scale) as i32,
                bottom: (r.bottom() * scale) as i32,
            };
            let holes = self.mem.hit_rects().map(to_px).collect();
            self.shared.caption.replace((to_px(self.mem.caption), holes));
        }
        Ok(())
    }

    /// Colours the thin system border of an `App` window.
    pub fn set_frame_color(&self, rgb: u32, dark: bool) {
        let color = COLORREF((rgb & 0xff) << 16 | rgb & 0xff00 | rgb >> 16);
        let dark = BOOL::from(dark);
        // SAFETY: both attributes are four bytes.
        unsafe {
            let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_BORDER_COLOR, (&raw const color).cast(), 4);
            let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), 4);
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: the pointer to `shared` is cleared before `shared` is freed.
        unsafe {
            if self.drop.is_some() {
                let _ = RevokeDragDrop(self.hwnd);
            }
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
            for icon in self.icons.drain(..) {
                let _ = DestroyIcon(icon);
            }
        }
        let id = self.id();
        QUEUE.with_borrow_mut(|q| q.retain(|(w, _)| *w != id));
    }
}

fn low(l: isize) -> i32 {
    i32::from(l as i16)
}

fn high(l: isize) -> i32 {
    i32::from((l >> 16) as i16)
}

/// Runs the app from inside a system modal loop (moving or resizing a window).
fn tick_in_modal_loop() {
    if IN_MODAL_LOOP.get()
        && let Some(tick) = TICK.with_borrow(Clone::clone)
    {
        tick();
    }
}

extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: the pointer is set in `Window::new` and cleared in `Drop`, both on this thread.
    // It is null for messages outside that range, which get the default handling.
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Shared;
        let Some(shared) = ptr.as_ref() else { return DefWindowProcW(hwnd, msg, wparam, lparam) };
        let at = |x: i32, y: i32| {
            let s = GetDpiForWindow(hwnd) as f32 / 96.0;
            point(x as f32 / s, y as f32 / s)
        };
        let here = || at(low(lparam.0), high(lparam.0));
        match msg {
            WM_MOUSEMOVE => {
                if !shared.tracking.replace(true) {
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut t);
                }
                push(hwnd, Event::PointerMove(here()));
            }
            WM_MOUSELEAVE => {
                shared.tracking.set(false);
                push(hwnd, Event::PointerLeave);
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                SetCapture(hwnd);
                push(hwnd, Event::PointerDown(button(msg), here()));
            }
            WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
                // Releasing the capture reports a cancel, which must come second.
                push(hwnd, Event::PointerUp(button(msg), here()));
                let _ = ReleaseCapture();
            }
            WM_MOUSEWHEEL => {
                let mut p = POINT { x: low(lparam.0), y: high(lparam.0) };
                let _ = ScreenToClient(hwnd, &mut p);
                push(hwnd, Event::Wheel(at(p.x, p.y), high(wparam.0 as isize) as f32 / 120.0));
            }
            WM_CAPTURECHANGED => push(hwnd, Event::PointerCancel),
            WM_KEYDOWN => {
                let down = |k: VIRTUAL_KEY| GetKeyState(i32::from(k.0)) < 0;
                // AltGr arrives as Ctrl and Alt together and types characters.
                let ctrl = down(VK_CONTROL) && !down(VK_MENU);
                push(hwnd, Event::Key(Key { code: VIRTUAL_KEY(wparam.0 as u16), ctrl, shift: down(VK_SHIFT), alt: false }));
            }
            // The others belong to Windows, such as Alt + F4 and Alt + Space.
            WM_SYSKEYDOWN if matches!(VIRTUAL_KEY(wparam.0 as u16), VK_LEFT | VK_RIGHT | VK_UP | VK_RETURN) => {
                push(hwnd, Event::Key(Key { code: VIRTUAL_KEY(wparam.0 as u16), ctrl: false, shift: false, alt: true }));
            }
            // The two buttons at the side of a mouse.
            WM_XBUTTONUP => {
                let code = if wparam.0 >> 16 & 0xffff == 1 { VK_BROWSER_BACK } else { VK_BROWSER_FORWARD };
                push(hwnd, Event::Key(Key { code, ctrl: false, shift: false, alt: false }));
                return LRESULT(1);
            }
            WM_CHAR => {
                // Characters such as emoji arrive as two halves.
                let unit = wparam.0 as u16;
                if (0xD800..0xDC00).contains(&unit) {
                    shared.high_surrogate.set(unit);
                } else {
                    let half = shared.high_surrogate.take();
                    let units = [half, unit];
                    let text = if (0xDC00..0xE000).contains(&unit) { &units[..] } else { &units[1..] };
                    for c in char::decode_utf16(text.iter().copied()).flatten().filter(|c| !c.is_control()) {
                        push(hwnd, Event::Text(c));
                    }
                }
            }
            WM_ACTIVATE => {
                let active = wparam.0 & 0xffff != 0;
                let events = shared.accessibility.borrow_mut().update_window_focus_state(active);
                if let Some(events) = events {
                    events.raise();
                }
                push(hwnd, Event::Activated(active));
            }
            // Windows would otherwise activate the bar on a click and take focus from the app in use.
            WM_MOUSEACTIVATE if shared.kind == Kind::Bar => return LRESULT(MA_NOACTIVATE as isize),
            WM_GETOBJECT => {
                let result = shared.accessibility.borrow_mut().handle_wm_getobject(wparam, lparam, &mut Activation(shared));
                if shared.tree.borrow().is_none() {
                    push(hwnd, Event::Resized);
                }
                // The conversion can send this same message again, so the adapter is not borrowed here.
                return result.map_or_else(|| DefWindowProcW(hwnd, msg, wparam, lparam), Into::into);
            }
            WM_ACCESSIBILITY_ACTION => {
                let mut waiting = ACTIONS.lock().unwrap_or_else(PoisonError::into_inner);
                for (_, request) in waiting.extract_if(.., |(window, _)| *window == hwnd.0 as isize) {
                    push(hwnd, Event::Accessibility(request));
                }
            }
            WM_CLOSE => push(hwnd, Event::Close),
            // Alt + F4 is meant for programs.
            WM_SYSCOMMAND if shared.kind == Kind::Ground && wparam.0 as u32 & 0xFFF0 == SC_CLOSE => {}
            // Windows puts a window that is clicked above the others.
            WM_WINDOWPOSCHANGING if shared.kind == Kind::Ground && !shared.ordering.get() => {
                (*(lparam.0 as *mut WINDOWPOS)).flags |= SWP_NOZORDER;
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_SIZE | WM_DPICHANGED => {
                if msg == WM_DPICHANGED {
                    let r = &*(lparam.0 as *const RECT);
                    let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                push(hwnd, Event::Resized);
                tick_in_modal_loop();
            }
            WM_ENTERSIZEMOVE => {
                IN_MODAL_LOOP.set(true);
                SetTimer(Some(hwnd), MODAL_TIMER, 8, None);
            }
            WM_EXITSIZEMOVE => {
                IN_MODAL_LOOP.set(false);
                let _ = KillTimer(Some(hwnd), MODAL_TIMER);
            }
            WM_TIMER if wparam.0 == MODAL_TIMER => tick_in_modal_loop(),
            WM_NCCALCSIZE if shared.kind == Kind::App && wparam.0 != 0 => {
                // The client area covers the whole window. A maximised window extends past the
                // screen by its frame, so that part is taken off again.
                if IsZoomed(hwnd).as_bool() {
                    let dpi = GetDpiForWindow(hwnd);
                    let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                    let (fx, fy) = (GetSystemMetricsForDpi(SM_CXFRAME, dpi) + pad, GetSystemMetricsForDpi(SM_CYFRAME, dpi) + pad);
                    let r = &mut (*(lparam.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0];
                    (r.left, r.right, r.top, r.bottom) = (r.left + fx, r.right - fx, r.top + fy, r.bottom - fy);
                }
                return LRESULT(0);
            }
            WM_NCHITTEST if shared.kind == Kind::App => {
                let mut p = POINT { x: low(lparam.0), y: high(lparam.0) };
                let _ = ScreenToClient(hwnd, &mut p);
                return LRESULT(app_hit_test(hwnd, shared, p) as isize);
            }
            WM_GETMINMAXINFO if shared.kind == Kind::App => {
                let s = GetDpiForWindow(hwnd) as f32 / 96.0;
                (*(lparam.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: (720.0 * s) as i32, y: (480.0 * s) as i32 };
            }
            WM_HOTKEY
            | WM_TIMER
            | WM_DEVICECHANGE
            | WM_DISPLAYCHANGE
            | WM_SETTINGCHANGE
            | WM_POWERBROADCAST
            | WM_TIMECHANGE
            | WM_ENDSESSION
            | WM_THEMECHANGED
            | WM_APP..=0xFFFF => {
                push(hwnd, Event::System { msg, wparam: wparam.0, lparam: lparam.0 });
                // The process may end as soon as this message returns, so the app must see it now.
                if msg == WM_ENDSESSION
                    && let Some(tick) = TICK.with_borrow(Clone::clone)
                {
                    tick();
                }
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
        }
        LRESULT(0)
    }
}

/// Whether Control and Shift are held now.
pub fn modifiers() -> (bool, bool) {
    // SAFETY: plain query.
    let down = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(k.0)) } < 0;
    (down(VK_CONTROL), down(VK_SHIFT))
}

fn button(msg: u32) -> Button {
    match msg {
        WM_LBUTTONDOWN | WM_LBUTTONUP => Button::Left,
        WM_RBUTTONDOWN | WM_RBUTTONUP => Button::Right,
        _ => Button::Middle,
    }
}

unsafe fn app_hit_test(hwnd: HWND, shared: &Shared, p: POINT) -> u32 {
    let mut size = RECT::default();
    let _ = GetClientRect(hwnd, &mut size);
    if !IsZoomed(hwnd).as_bool() {
        let edge = (6.0 * GetDpiForWindow(hwnd) as f32 / 96.0) as i32;
        let (l, r, t, b) = (p.x < edge, p.x >= size.right - edge, p.y < edge, p.y >= size.bottom - edge);
        match (l, r, t, b) {
            (true, _, true, _) => return HTTOPLEFT,
            (_, true, true, _) => return HTTOPRIGHT,
            (true, _, _, true) => return HTBOTTOMLEFT,
            (_, true, _, true) => return HTBOTTOMRIGHT,
            (true, ..) => return HTLEFT,
            (_, true, ..) => return HTRIGHT,
            (_, _, true, _) => return HTTOP,
            (_, _, _, true) => return HTBOTTOM,
            _ => {}
        }
    }
    let inside = |r: &RECT| p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom;
    let caption = shared.caption.borrow();
    if inside(&caption.0) && !caption.1.iter().any(inside) { HTCAPTION } else { HTCLIENT }
}
