//! Monet Task Manager. `monet --tasks` runs it as a process of its own, so that it works when the shell hangs, and the other way round.

use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use monet_material::{Color, motion, shape, text};
use monet_platform::{
    Wake, apps,
    icons::{IconLoader, IconSource},
    processes::{self, Monitor, Priority, Process, Sample},
    services::{self, Connection, Service, ServiceState, Startup},
};
use monet_ui::{Align, Emphasis, Gfx, Icon, Info, Point, Rect, Role, Sense, Ui, clipboard, id, point, rect};
use serde::{Deserialize, Serialize};
use windows::{Win32::UI::Input::KeyboardAndMouse::*, core::w};

use crate::{
    apart::{self, Menu, Notice, View, Win, item, menu, rail_item, title_bar},
    cx::{Icons, duration_text},
    files::size_text,
    programs,
};

const FILE: &str = "tasks.toml";
const LINE: f32 = 40.0;
/// Samples in a graph.
const HISTORY: usize = 90;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Page {
    #[default]
    Processes,
    Performance,
    Startup,
    Services,
    Connections,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Mode {
    /// One line for each program with all its processes.
    #[default]
    Apps,
    Tree,
    List,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Column {
    Name,
    Pid,
    #[default]
    Cpu,
    Memory,
    Disk,
    Gpu,
    Threads,
}

const COLUMNS: [(Column, &str, f32); 7] = [
    (Column::Name, "Name", 0.0),
    (Column::Pid, "Number", 72.0),
    (Column::Cpu, "Processor", 104.0),
    (Column::Memory, "Memory", 92.0),
    (Column::Disk, "Disk", 96.0),
    (Column::Gpu, "Graphics", 84.0),
    (Column::Threads, "Threads", 72.0),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Prefs {
    page: Page,
    mode: Mode,
    sort: Column,
    descending: bool,
    /// Milliseconds between two samples. 0 stands still.
    every: u32,
    cores: bool,
    /// Leaves out the processes of Windows and of other users.
    own_only: bool,
    hidden: Vec<Column>,
    ask: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            page: Page::Processes,
            mode: Mode::Apps,
            sort: Column::Cpu,
            descending: true,
            every: 1000,
            cores: false,
            own_only: false,
            hidden: vec![Column::Gpu, Column::Threads],
            ask: false,
        }
    }
}

/// Which process, also after the list has changed.
type Key = (u32, i64);

fn key(p: &Process) -> Key {
    (p.pid, p.created)
}

/// A line of the list. The numbers are sums where it stands for several processes.
#[derive(Clone, Debug)]
struct Line {
    index: usize,
    depth: u8,
    /// How many processes are below it.
    below: usize,
    open: bool,
    cpu: f32,
    memory: u64,
    io: f64,
    gpu: f32,
    threads: u32,
    hung: bool,
    suspended: bool,
    app: bool,
}

#[derive(Clone)]
enum Act {
    End(Key),
    EndTree(Key),
    Close(Key),
    Show(Key),
    Efficient(Key, bool),
    Priorities(Key, Point),
    SetPriority(Key, Priority),
    Folder(PathBuf),
    Copy(String),
    Column(Column),
    Every(u32),
    Windows,
    Own,
    Ask,
    Service(String, bool),
}

/// What is read in the background for the other pages.
#[derive(Default)]
struct Lists {
    services: Arc<Vec<Service>>,
    startup: Arc<Vec<Startup>>,
    connections: Arc<Vec<Connection>>,
}

struct Tasks {
    prefs: Prefs,
    monitor: Monitor,
    wake: Wake,
    icons: Icons,
    sample: Arc<Sample>,
    lines: Vec<Line>,
    stale: bool,
    search: String,
    open: HashSet<Key>,
    chosen: Option<Key>,
    menu: Option<Menu<Act>>,
    /// Waits for a yes.
    asking: Option<(Key, bool)>,
    notice: Notice,
    history: VecDeque<Arc<Sample>>,
    shown: usize,
    lists: Arc<Mutex<Lists>>,
    results: Arc<Mutex<Vec<String>>>,
    processor: String,
    visible: bool,
    front: bool,
}

pub fn run() {
    apart::run(&programs::TASKS, w!("MonetTasks"), (1040.0, 720.0), 0, |wake, _| {
        let prefs: Prefs =
            std::fs::read_to_string(monet_recovery::state_dir().join(FILE)).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default();
        let tasks = Tasks {
            monitor: Monitor::start(Duration::from_millis(u64::from(prefs.every.max(500))), wake.clone()),
            icons: Icons::new(IconLoader::start(wake.clone())),
            wake,
            prefs,
            sample: Arc::default(),
            lines: vec![],
            stale: true,
            search: String::new(),
            open: HashSet::new(),
            chosen: None,
            menu: None,
            asking: None,
            notice: Notice::default(),
            history: VecDeque::new(),
            shown: 0,
            lists: Arc::default(),
            results: Arc::default(),
            processor: processes::processor_name(),
            visible: true,
            front: true,
        };
        tasks.pace();
        tasks.load_page();
        tasks
    });
}

impl View for Tasks {
    fn draw(&mut self, ui: &mut Ui, win: &mut Win) {
        draw(ui, self, win);
    }

    fn news(&mut self, gfx: &Gfx, lost: bool) {
        if lost {
            self.icons.clear();
        }
        self.icons.receive(gfx);
        for text in std::mem::take(&mut *self.results.lock().unwrap_or_else(PoisonError::into_inner)) {
            self.notice.say(text);
        }
        let new = self.monitor.latest();
        if !Arc::ptr_eq(&new, &self.sample) {
            // The processes are not needed for the graphs, and are most of it.
            self.history.push_back(Arc::new(Sample { processes: vec![], ..(*new).clone() }));
            while self.history.len() > HISTORY {
                self.history.pop_front();
            }
            self.sample = new;
            self.stale = true;
            if self.prefs.page == Page::Connections {
                self.load_page();
            }
        }
    }

    fn shown(&mut self, visible: bool, front: bool) {
        (self.visible, self.front) = (visible, front);
        self.pace();
    }

    fn end(&mut self) {
        self.save();
    }
}

impl Tasks {
    fn save(&self) {
        let text = toml::to_string(&self.prefs).unwrap_or_default();
        if let Err(error) = crate::config::write_atomic(FILE, &text) {
            monet_recovery::log(&format!("{FILE}: {error}"));
        }
    }

    /// Looks less often while something else is in front, and not at all while the window cannot be seen.
    fn pace(&self) {
        let every = u64::from(self.prefs.every) * if self.front { 1 } else { 2 };
        self.monitor.set_every((self.visible && every > 0).then(|| Duration::from_millis(every)));
    }

    /// Reads what a page shows besides the processes.
    fn load_page(&self) {
        let (lists, wake, page) = (self.lists.clone(), self.wake.clone(), self.prefs.page);
        if matches!(page, Page::Startup | Page::Services | Page::Connections) {
            std::thread::spawn(move || {
                let put = |change: &mut dyn FnMut(&mut Lists)| change(&mut lists.lock().unwrap_or_else(PoisonError::into_inner));
                match page {
                    Page::Startup => {
                        let new = Arc::new(services::startup());
                        put(&mut |l| l.startup = new.clone());
                    }
                    Page::Services => {
                        let new = Arc::new(services::services());
                        put(&mut |l| l.services = new.clone());
                    }
                    _ => {
                        let mut new = services::connections();
                        new.sort_by_key(|c| (c.state != "Connected", c.pid, !c.tcp, c.local.1));
                        let new = Arc::new(new);
                        put(&mut |l| l.connections = new.clone());
                    }
                }
                wake();
            });
        }
    }

    fn find(&self, wanted: Key) -> Option<&Process> {
        self.sample.processes.iter().find(|p| key(p) == wanted)
    }

    /// Everything that a line stands for.
    fn group(&self, wanted: Key) -> Vec<Process> {
        let Some(root) = self.find(wanted) else { return vec![] };
        if self.prefs.mode != Mode::Apps {
            return vec![root.clone()];
        }
        let groups = groups(&self.sample.processes);
        let all = &self.sample.processes;
        let is_root = groups.iter().find(|(root, _)| key(&all[**root]) == wanted);
        // The children first, or the main process might start them again.
        is_root.map_or(vec![root.clone()], |(_, members)| members.iter().rev().map(|i| all[*i].clone()).collect())
    }

    /// Does something with processes in the background, since a hanging one can take its time.
    fn work(&self, targets: Vec<Process>, work: impl Fn(&Process) -> Result<(), String> + Send + 'static) {
        let (results, wake, look) = (self.results.clone(), self.wake.clone(), !targets.is_empty());
        std::thread::spawn(move || {
            let mut failed = vec![];
            for p in &targets {
                if let Err(why) = work(p) {
                    failed.push((p.facts.title.clone(), why));
                }
            }
            if let Some((name, why)) = failed.pop() {
                let more = if failed.is_empty() { String::new() } else { format!(", and {} more", failed.len()) };
                results.lock().unwrap_or_else(PoisonError::into_inner).push(format!("{name}{more}: {why}."));
                wake();
            }
        });
        if look {
            self.monitor.look_now();
        }
    }

    fn end_now(&mut self, wanted: Key, tree: bool) {
        let targets = match self.find(wanted) {
            Some(root) if tree => processes::tree(&self.sample.processes, root).into_iter().cloned().collect(),
            _ => self.group(wanted),
        };
        self.work(targets, |p| match processes::end(p) {
            // It went with the one that had started it.
            Err(why) if why.starts_with("It has ended") => Ok(()),
            other => other,
        });
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::End(k) | Act::EndTree(k) => {
                let tree = matches!(act, Act::EndTree(_));
                if self.prefs.ask {
                    self.asking = Some((k, tree));
                } else {
                    self.end_now(k, tree);
                }
            }
            Act::Close(k) => self.group(k).iter().for_each(processes::close_windows),
            Act::Show(k) => {
                if let Some((window, _)) = self.group(k).iter().find_map(|p| p.windows.first().cloned()) {
                    monet_platform::windows_list::activate(window);
                }
            }
            Act::Efficient(k, on) => self.work(self.group(k), move |p| processes::set_efficient(p, on)),
            Act::SetPriority(k, priority) => self.work(self.group(k), move |p| processes::set_priority(p, priority)),
            Act::Priorities(k, at) => {
                let now = self.find(k).map(|p| Priority::of(p.priority));
                let all = [
                    (Priority::High, "High"),
                    (Priority::AboveNormal, "Above normal"),
                    (Priority::Normal, "Normal"),
                    (Priority::BelowNormal, "Below normal"),
                    (Priority::Low, "Low"),
                ];
                let icon = |p| if Some(p) == now { Icon::CHECK } else { Icon::BOLT };
                self.menu = Some(Menu { at, groups: vec![all.map(|(p, name)| item(icon(p), name, Act::SetPriority(k, p))).into()] });
            }
            Act::Folder(path) => {
                std::thread::spawn(move || apps::show_in_folder(&path));
            }
            Act::Copy(text) => clipboard::set_text(&text),
            Act::Column(column) => {
                if self.prefs.hidden.contains(&column) {
                    self.prefs.hidden.retain(|c| *c != column);
                } else {
                    self.prefs.hidden.push(column);
                }
                self.save();
            }
            Act::Every(ms) => {
                self.prefs.every = ms;
                self.pace();
                self.save();
            }
            Act::Own => {
                self.prefs.own_only = !self.prefs.own_only;
                self.stale = true;
                self.save();
            }
            Act::Ask => {
                self.prefs.ask = !self.prefs.ask;
                self.save();
            }
            Act::Windows => {
                std::thread::spawn(|| apps::open("taskmgr.exe"));
            }
            Act::Service(name, start) => {
                let (lists, wake) = (self.lists.clone(), self.wake.clone());
                std::thread::spawn(move || {
                    if services::control(&name, start).is_ok() {
                        // It does not happen at once.
                        for _ in 0..4 {
                            std::thread::sleep(Duration::from_millis(700));
                            let new = Arc::new(services::services());
                            lists.lock().unwrap_or_else(PoisonError::into_inner).services = new;
                            wake();
                        }
                    }
                });
            }
        }
    }

    /// Works out the lines again when something has changed.
    fn refresh(&mut self) {
        if std::mem::take(&mut self.stale) {
            self.lines = lines(&self.sample.processes, &self.prefs, &self.search, &self.open);
            if self.chosen.is_some_and(|k| self.find(k).is_none()) {
                self.chosen = None;
            }
        }
    }
}

// ---- the list ------------------------------------------------------------------------------------

/// Processes of the same program that started each other, by the first of them.
fn groups(all: &[Process]) -> HashMap<usize, Vec<usize>> {
    let by_pid: HashMap<u32, usize> = all.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..all.len() {
        let mut root = i;
        // A loop is not possible, because each parent is older. The limit is for two with the same time.
        for _ in 0..64 {
            let p = &all[root];
            let Some(&up) = by_pid.get(&p.parent) else { break };
            let same = p.facts.path.is_some() && all[up].facts.path == p.facts.path && all[up].created <= p.created && up != root;
            if !same {
                break;
            }
            root = up;
        }
        groups.entry(root).or_default().push(i);
    }
    // The first one is the root.
    for (root, members) in &mut groups {
        members.sort_by_key(|i| (i != root, all[*i].created));
    }
    groups
}

fn single(all: &[Process], index: usize, depth: u8) -> Line {
    let p = &all[index];
    Line {
        index,
        depth,
        below: 0,
        open: false,
        cpu: p.cpu,
        memory: p.memory,
        io: p.io,
        gpu: p.gpu,
        threads: p.threads,
        hung: p.hung,
        suspended: p.suspended,
        app: !p.windows.is_empty(),
    }
}

fn compare(all: &[Process], a: &Line, b: &Line, column: Column, descending: bool) -> Ordering {
    let name = |l: &Line| all[l.index].facts.title.to_lowercase();
    let order = match column {
        Column::Name => name(b).cmp(&name(a)),
        Column::Pid => all[a.index].pid.cmp(&all[b.index].pid),
        Column::Cpu => a.cpu.total_cmp(&b.cpu),
        Column::Memory => a.memory.cmp(&b.memory),
        Column::Disk => a.io.total_cmp(&b.io),
        Column::Gpu => a.gpu.total_cmp(&b.gpu),
        Column::Threads => a.threads.cmp(&b.threads),
    };
    let order = if descending { order.reverse() } else { order };
    // Without this, the many lines with nothing to do would jump around.
    order.then_with(|| b.memory.cmp(&a.memory)).then_with(|| all[a.index].pid.cmp(&all[b.index].pid))
}

fn lines(all: &[Process], prefs: &Prefs, search: &str, open: &HashSet<Key>) -> Vec<Line> {
    let search = search.trim().to_lowercase();
    let me = all.iter().find(|p| p.pid == std::process::id()).map(|p| p.session);
    let wanted = |i: usize| {
        let p = &all[i];
        let own = !prefs.own_only || (Some(p.session) == me && p.facts.path.is_some());
        let found = || {
            let title = p.facts.title.to_lowercase().contains(&search) || p.facts.name.to_lowercase().contains(&search);
            title || p.pid.to_string() == search || p.windows.iter().any(|w| w.1.to_lowercase().contains(&search))
        };
        own && (search.is_empty() || found())
    };
    let sort = |list: &mut Vec<Line>| list.sort_by(|a, b| compare(all, a, b, prefs.sort, prefs.descending));
    let mut out = vec![];
    match prefs.mode {
        Mode::List => {
            out = (0..all.len()).filter(|i| wanted(*i)).map(|i| single(all, i, 0)).collect();
            sort(&mut out);
        }
        Mode::Apps => {
            let groups = groups(all);
            let mut heads: Vec<Line> = groups
                .iter()
                .filter(|(_, members)| members.iter().any(|i| wanted(*i)))
                .map(|(root, members)| {
                    let mut line = single(all, *root, 0);
                    (line.below, line.open) = (members.len() - 1, open.contains(&key(&all[*root])));
                    for p in members[1..].iter().map(|i| &all[*i]) {
                        line.cpu += p.cpu;
                        line.memory += p.memory;
                        line.io += p.io;
                        line.gpu = line.gpu.max(p.gpu);
                        line.threads += p.threads;
                        line.hung |= p.hung;
                        line.app |= !p.windows.is_empty();
                        line.suspended &= p.suspended;
                    }
                    line
                })
                .collect();
            sort(&mut heads);
            for head in heads {
                let (root, is_open) = (head.index, head.open && head.below > 0);
                out.push(head);
                if is_open {
                    let mut members: Vec<Line> = groups[&root].iter().map(|i| single(all, *i, 1)).collect();
                    sort(&mut members);
                    out.extend(members);
                }
            }
        }
        Mode::Tree => {
            let by_pid: HashMap<u32, usize> = all.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
            let mut children: HashMap<Option<usize>, Vec<usize>> = HashMap::new();
            for (i, p) in all.iter().enumerate() {
                // An older one cannot be a child: its parent has ended, and the number is that of another process now.
                let up = by_pid.get(&p.parent).copied().filter(|up| *up != i && (all[*up].created, all[*up].pid) < (p.created, p.pid));
                children.entry(up).or_default().push(i);
            }
            let sorted = |list: Option<&Vec<usize>>, depth: u8| {
                let mut list: Vec<Line> = list.into_iter().flatten().map(|i| single(all, *i, depth)).collect();
                sort(&mut list);
                list.reverse();
                list
            };
            let mut stack = sorted(children.get(&None), 0);
            while let Some(mut line) = stack.pop() {
                let below = children.get(&Some(line.index));
                line.below = below.map_or(0, Vec::len);
                // In the tree the set holds what is closed.
                line.open = !open.contains(&key(&all[line.index]));
                if line.open || !search.is_empty() {
                    stack.extend(sorted(below, line.depth.saturating_add(1)));
                }
                if wanted(line.index) {
                    out.push(line);
                }
            }
        }
    }
    out
}

// ---- drawing -------------------------------------------------------------------------------------

fn draw(ui: &mut Ui, st: &mut Tasks, win: &mut Win) {
    let s = ui.s;
    st.refresh();
    ui.fill(ui.bounds, 0.0, if s.dark { s.surface_container_low } else { s.surface_container });
    let mut area = ui.bounds;
    let mut bar = area.cut_top(56.0);
    title_bar(ui, win, &mut bar);
    bar.cut_left(20.0);
    ui.text(bar.cut_left(196.0), "Task Manager", text::TITLE_LARGE, s.on_surface, Align::Start);
    let field = rect(bar.x, bar.y + 8.0, bar.w.min(420.0), 40.0);
    let searches = matches!(st.prefs.page, Page::Processes | Page::Services | Page::Connections);
    if searches && ui.search_bar(id("tasks-search"), field, &mut st.search, "Search by name, window or number") {
        st.stale = true;
        st.refresh();
        ui.scroll_to(id("tasks-list"), 0.0);
    }
    let at = rect(bar.right() - 40.0, bar.y + 8.0, 40.0, 40.0);
    if ui.icon_button(id("tasks-more"), at, Icon::MORE_HORIZ, "More", Emphasis::Plain, None).clicked {
        let p = &st.prefs;
        let check = |on| if on { Icon::CHECK } else { Icon::CIRCLE };
        let speed = |ms, label: &str| item(check(p.every == ms), label, Act::Every(ms));
        let columns =
            COLUMNS[1..].iter().map(|c| item(check(!p.hidden.contains(&c.0)), format!("Show {}", c.1.to_lowercase()), Act::Column(c.0)));
        st.menu = Some(Menu {
            at: point(at.right() - 260.0, at.bottom() + 4.0),
            groups: vec![
                vec![
                    speed(500, "Two times in a second"),
                    speed(1000, "Every second"),
                    speed(3000, "Every 3 seconds"),
                    speed(0, "Stand still"),
                ],
                columns.collect(),
                vec![
                    item(check(p.own_only), "Only my programs", Act::Own),
                    item(check(p.ask), "Ask before something is ended", Act::Ask),
                    item(Icon::OPEN_IN_NEW, "Task Manager of Windows", Act::Windows),
                ],
            ],
        });
    }
    let mut rail = area.cut_left(212.0).inset(12.0);
    for (page, icon, label) in [
        (Page::Processes, Icon::APPS, "Processes"),
        (Page::Performance, Icon::MONITORING, "Performance"),
        (Page::Startup, Icon::BOLT, "Startup"),
        (Page::Services, Icon::DNS, "Services"),
        (Page::Connections, Icon::PUBLIC, "Connections"),
    ] {
        if rail_item(ui, rail.cut_top(44.0), icon, label, st.prefs.page == page) && st.prefs.page != page {
            st.prefs.page = page;
            st.search.clear();
            st.stale = true;
            st.load_page();
            ui.redraw();
        }
        rail.cut_top(4.0);
    }
    if rail.h > 170.0 {
        overview(ui, st, rail.cut_bottom(150.0));
    }
    area.cut_right(12.0);
    area.cut_bottom(12.0);
    match st.prefs.page {
        Page::Processes => processes_page(ui, st, area),
        Page::Performance => performance(ui, st, area),
        Page::Startup => startup_page(ui, st, area),
        Page::Services => services_page(ui, st, area),
        Page::Connections => connections_page(ui, st, area),
    }
    st.notice.draw(ui);
    question(ui, st);
    if let Some(act) = menu(ui, &mut st.menu) {
        st.act(act);
        ui.redraw();
    }
    for k in std::mem::take(&mut ui.mem.keys) {
        match (k.code, k.ctrl) {
            (VK_F, true) => ui.mem.focus = id("tasks-search"),
            (VK_ESCAPE, _) if !st.search.is_empty() => {
                st.search.clear();
                st.stale = true;
            }
            (VK_F5, _) => {
                st.monitor.look_now();
                st.load_page();
            }
            _ => {
                ui.mem.keys.push(k);
                continue;
            }
        }
        ui.redraw();
    }
}

fn percent(value: f32) -> String {
    let p = value * 100.0;
    if p > 0.0 && p < 10.0 { format!("{p:.1} %") } else { format!("{p:.0} %") }
}

fn rate(bytes: f64) -> String {
    if bytes < 1.0 { "0".into() } else { format!("{}/s", size_text(bytes as u64)) }
}

/// Four numbers below the pages.
fn overview(ui: &mut Ui, st: &Tasks, r: Rect) {
    let s = ui.s;
    ui.fill(r, shape::L, s.surface_container_high);
    let mut inner = r.inset(16.0);
    let x = &st.sample;
    let used = x.memory_used as f32 / x.memory_total.max(1) as f32;
    let busiest = x.disks.iter().map(|d| d.busy).fold(0.0, f32::max);
    for (i, (name, value)) in [("Processor", x.cpu), ("Memory", used), ("Disk", busiest), ("Graphics", x.gpu)].into_iter().enumerate() {
        let mut row = inner.cut_top(29.5);
        let label = row.cut_top(16.0);
        ui.text(label, name, text::LABEL_MEDIUM, s.on_surface_variant, Align::Start);
        ui.text(label, &percent(value), text::LABEL_MEDIUM, s.on_surface, Align::End);
        let t = ui.spring(id(("overview", i)), 0, value, motion::SLOW_EFFECTS).clamp(0.0, 1.0);
        let track = rect(row.x, row.y + 4.0, row.w, 4.0);
        ui.fill(track, 2.0, s.secondary_container);
        ui.fill(rect(track.x, track.y, (track.w * t).max(4.0), 4.0), 2.0, if value > 0.9 { s.error } else { s.primary });
    }
}

fn card(ui: &mut Ui, r: Rect) {
    let s = ui.s;
    ui.fill(r, shape::L_INCREASED, if s.dark { s.surface_container } else { s.surface_bright });
}

/// The widths that the columns take in this width.
fn columns(prefs: &Prefs, width: f32) -> Vec<(Column, &'static str, f32)> {
    let mut all: Vec<_> = COLUMNS.iter().filter(|c| !prefs.hidden.contains(&c.0)).copied().collect();
    let rest: f32 = all.iter().map(|c| c.2).sum();
    all[0].2 = (width - rest).max(160.0);
    all
}

fn processes_page(ui: &mut Ui, st: &mut Tasks, mut area: Rect) {
    let s = ui.s;
    let mut top = area.cut_top(48.0);
    let modes = [Mode::Apps, Mode::Tree, Mode::List];
    let now = modes.iter().position(|m| *m == st.prefs.mode).unwrap_or(0);
    if let Some(i) = ui.choice(id("tasks-mode"), rect(top.x, top.y + 4.0, 300.0, 36.0), &["Programs", "Tree", "List"], now) {
        (st.prefs.mode, st.stale) = (modes[i], true);
        // The set means something else in the tree.
        st.open.clear();
        ui.redraw();
    }
    let w = ui.button_width("End", true);
    let end = top.cut_right(w).centered(w, 40.0);
    ui.with_alpha(if st.chosen.is_some() { 1.0 } else { 0.38 }, |ui| {
        let clicked = ui.button(id("tasks-end"), end, "End", Some(Icon::BLOCK), Emphasis::Tonal).clicked;
        if let (true, Some(k)) = (clicked, st.chosen) {
            st.act(Act::End(k));
        }
    });
    top.cut_right(16.0);
    let count = format!("{} processes, {} threads", st.sample.processes.len(), st.sample.threads);
    ui.text(top, &count, text::BODY_MEDIUM, s.on_surface_variant, Align::End);
    area.cut_top(4.0);
    card(ui, area);
    let mut inner = area.inset_xy(8.0, 0.0);
    let columns = columns(&st.prefs, inner.w - 24.0);
    let mut head = inner.cut_top(44.0).inset_xy(12.0, 0.0);
    for (column, name, w) in &columns {
        let at = head.cut_left(*w);
        let resp = ui.interact(id(("tasks-column", name)), at, Sense::CLICK, Info::button(name));
        ui.state_layer(&resp, at.inset_xy(0.0, 6.0), shape::S, s.on_surface);
        let on = st.prefs.sort == *column;
        let color = if on { s.primary } else { s.on_surface_variant };
        let style = if on { text::LABEL_LARGE.emphasized() } else { text::LABEL_LARGE };
        let arrow = if st.prefs.descending { " \u{2193}" } else { " \u{2191}" };
        let label = format!("{name}{}", if on { arrow } else { "" });
        ui.text(at.inset_xy(6.0, 0.0), &label, style, color, if *column == Column::Name { Align::Start } else { Align::End });
        if resp.clicked {
            let p = &mut st.prefs;
            (p.descending, p.sort) = (if on { !p.descending } else { true }, *column);
            st.stale = true;
            ui.redraw();
        }
    }
    ui.fill(rect(inner.x, inner.y, inner.w, 1.0), 0.0, s.outline_variant);
    inner.cut_top(1.0);
    inner.cut_bottom(4.0);
    list_keys(ui, st, inner);
    let all = st.sample.clone();
    let lines = std::mem::take(&mut st.lines);
    if lines.is_empty() && !st.search.is_empty() {
        ui.text(inner, "Nothing found", text::BODY_LARGE, s.on_surface_variant, Align::Center);
    }
    ui.scroll(id("tasks-list"), inner, lines.len() as f32 * LINE + 4.0, |ui, c| {
        let first = ((inner.y - c.y) / LINE).max(0.0) as usize;
        let count = (inner.h / LINE) as usize + 2;
        for (n, line) in lines.iter().enumerate().skip(first).take(count) {
            let r = rect(c.x, c.y + 2.0 + n as f32 * LINE, c.w - 12.0, LINE);
            line_view(ui, st, &all.processes, line, r, &columns);
        }
    });
    if !st.stale {
        st.lines = lines;
    }
}

fn list_keys(ui: &mut Ui, st: &mut Tasks, view: Rect) {
    if st.menu.is_some() || st.asking.is_some() {
        return;
    }
    let all = st.sample.clone();
    let at = |st: &Tasks| st.lines.iter().position(|l| Some(key(&all.processes[l.index])) == st.chosen);
    let mut to = None;
    if ui.take_key(VK_DOWN) {
        to = Some(at(st).map_or(0, |i| i + 1));
    }
    if ui.take_key(VK_UP) {
        to = Some(at(st).map_or(0, |i| i.saturating_sub(1)));
    }
    if let Some(i) = to.filter(|_| !st.lines.is_empty()).map(|i| i.min(st.lines.len() - 1)) {
        st.chosen = Some(key(&all.processes[st.lines[i].index]));
        ui.scroll_into_view(id("tasks-list"), view.h, i as f32 * LINE, (i + 1) as f32 * LINE + 4.0);
        ui.redraw();
    }
    let typing = ui.is_typing();
    if let Some(chosen) = st.chosen.filter(|_| !typing) {
        if ui.take_key(VK_DELETE) {
            st.act(Act::End(chosen));
        }
        let closed_set = st.prefs.mode == Mode::Tree;
        for (code, open) in [(VK_RIGHT, true), (VK_LEFT, false)] {
            if ui.take_key(code) {
                if open != closed_set {
                    st.open.insert(chosen);
                } else {
                    st.open.remove(&chosen);
                }
                st.stale = true;
                ui.redraw();
            }
        }
    }
    // Typing anywhere searches.
    let typed = if typing { String::new() } else { ui.take_text() };
    if !typed.trim().is_empty() {
        st.search.push_str(typed.trim());
        st.stale = true;
        ui.mem.focus = id("tasks-search");
        ui.select_text(id("tasks-search"), st.search.len(), st.search.len());
        ui.redraw();
    }
}

fn line_view(ui: &mut Ui, st: &mut Tasks, all: &[Process], line: &Line, r: Rect, columns: &[(Column, &'static str, f32)]) {
    let s = ui.s;
    let p = &all[line.index];
    let k = key(p);
    let on = st.chosen == Some(k);
    // A program and its first process are two lines about the same process.
    let resp = ui.interact(id(("task", k, line.depth)), r, Sense::CLICK, Info::toggle(Role::ListItem, &p.facts.title, on));
    if on {
        ui.fill(r, shape::M, s.secondary_container);
    }
    ui.state_layer(&resp, r, shape::M, s.on_surface);
    let color = if on { s.on_secondary_container } else { s.on_surface };
    let mut inner = r.inset_xy(12.0, 0.0);
    for (column, _, w) in columns {
        let mut at = inner.cut_left(*w);
        let (value, heat) = match column {
            Column::Name => {
                at.cut_left(f32::from(line.depth.min(12)) * 20.0);
                let arrow = at.cut_left(24.0);
                if line.below > 0 {
                    let icon = if line.open { Icon::KEYBOARD_ARROW_DOWN } else { Icon::CHEVRON_RIGHT };
                    let label = if line.open { "Close" } else { "Open" };
                    if ui.icon_button(id(("task-open", k)), arrow.centered(24.0, 24.0), icon, label, Emphasis::Plain, None).clicked {
                        if !st.open.remove(&k) {
                            st.open.insert(k);
                        }
                        st.stale = true;
                        ui.redraw();
                    }
                }
                at.cut_left(4.0);
                let face = at.cut_left(24.0).centered(24.0, 24.0);
                let icon = p.facts.path.clone().map(IconSource::Path);
                if !icon.is_some_and(|i| st.icons.draw(ui, &i, face, 0.0, !ui.is_scrolling(id("tasks-list")))) {
                    ui.icon(face, Icon::SETTINGS_APPLICATIONS, 20.0, 0.0, s.on_surface_variant);
                }
                at.cut_left(12.0);
                let state = match (line.hung, line.suspended) {
                    (true, _) => Some((Icon::ERROR, "Does not answer", s.error)),
                    (_, true) => Some((Icon::ECO, "Asleep", s.tertiary)),
                    _ => None,
                };
                if let Some((icon, label, color)) = state {
                    let w = ui.gfx.measure(label, text::LABEL_MEDIUM) + 26.0;
                    if at.w > w + 120.0 {
                        let mut at = at.cut_right(w);
                        ui.icon(at.cut_left(16.0), icon, 16.0, 1.0, color);
                        ui.text(at, label, text::LABEL_MEDIUM, color, Align::End);
                    }
                }
                let window = p.windows.first().filter(|_| line.below == 0 && st.prefs.mode == Mode::List);
                let title = window.map_or(p.facts.title.clone(), |w| format!("{} \u{2013} {}", p.facts.title, w.1));
                let title = if line.below > 0 && st.prefs.mode == Mode::Apps { format!("{title} ({})", line.below + 1) } else { title };
                ui.text(at, &title, if line.app { text::BODY_MEDIUM.emphasized() } else { text::BODY_MEDIUM }, color, Align::Start);
                continue;
            }
            Column::Pid => (p.pid.to_string(), 0.0),
            Column::Cpu => (percent(line.cpu), line.cpu * 2.0),
            Column::Memory => (size_text(line.memory), line.memory as f32 / st.sample.memory_total.max(1) as f32 * 4.0),
            Column::Disk => (rate(line.io), (line.io / 100e6) as f32),
            Column::Gpu => (percent(line.gpu), line.gpu),
            Column::Threads => (line.threads.to_string(), 0.0),
        };
        if heat > 0.02 && !on {
            ui.fill(at.inset_xy(2.0, 4.0), shape::S, s.primary.alpha((heat * 0.35).min(0.3)));
        }
        ui.text(at.inset_xy(6.0, 0.0), &value, text::BODY_MEDIUM, color, Align::End);
    }
    if resp.clicked {
        st.chosen = Some(k);
        ui.redraw();
    }
    if resp.right_clicked {
        st.chosen = Some(k);
        let at = ui.pointer().unwrap_or(r.center());
        let mut windows = vec![];
        if line.app {
            windows.push(item(Icon::SELECT_WINDOW, "Go to the window", Act::Show(k)));
            windows.push(item(Icon::CLOSE, "Close the window", Act::Close(k)));
        }
        let efficient = processes::is_efficient(p);
        let mut ends = vec![item(Icon::BLOCK, "End", Act::End(k))];
        if line.below > 0 || st.prefs.mode != Mode::Apps {
            ends.push(item(Icon::ACCOUNT_TREE, "End with everything it started", Act::EndTree(k)));
        }
        let mut more = vec![item(Icon::CONTENT_COPY, "Copy name and number", Act::Copy(format!("{} ({})", p.facts.name, p.pid)))];
        if let Some(path) = &p.facts.path {
            more.push(item(Icon::CONTENT_COPY, "Copy path", Act::Copy(path.to_string_lossy().into_owned())));
            more.push(item(Icon::FOLDER_OPEN, "Show in folder", Act::Folder(path.clone())));
        }
        let pace = vec![
            item(Icon::BOLT, "Priority\u{2026}", Act::Priorities(k, at)),
            item(if efficient { Icon::CHECK } else { Icon::ECO }, "Efficiency mode", Act::Efficient(k, !efficient)),
        ];
        st.menu = Some(Menu { at, groups: vec![windows, ends, pace, more] });
        ui.redraw();
    }
}

fn question(ui: &mut Ui, st: &mut Tasks) {
    let Some((k, tree)) = st.asking else { return };
    let Some(name) = st.find(k).map(|p| p.facts.title.clone()) else {
        st.asking = None;
        return;
    };
    let s = ui.s;
    let shade = Info { role: Role::GenericContainer, label: "", toggled: None, value: None };
    ui.interact(id("tasks-shade"), ui.bounds, Sense::CLICK, shade);
    ui.fill(ui.bounds, 0.0, s.scrim.alpha(0.32));
    let r = ui.bounds.centered(400.0, 196.0);
    ui.shadow(r, shape::XL, 1.0);
    ui.fill(r, shape::XL, s.surface_container_high);
    let mut inner = r.inset(24.0);
    ui.text(inner.cut_top(32.0), &format!("End {name}?"), text::HEADLINE_SMALL, s.on_surface, Align::Start);
    inner.cut_top(12.0);
    let words = if tree { "It ends with everything it has started. What is not saved is lost." } else { "What is not saved is lost." };
    ui.paragraph(inner.cut_top(44.0), words, text::BODY_MEDIUM, s.on_surface_variant, Align::Start, 2);
    let mut foot = inner.cut_bottom(40.0);
    let w = ui.button_width("End", false);
    let yes = ui.button(id("tasks-yes"), foot.cut_right(w), "End", None, Emphasis::Filled).clicked || ui.take_key(VK_RETURN);
    foot.cut_right(8.0);
    let w = ui.button_width("Cancel", false);
    let no = ui.button(id("tasks-no"), foot.cut_right(w), "Cancel", None, Emphasis::Plain).clicked || ui.take_key(VK_ESCAPE);
    if yes || no {
        st.asking = None;
        ui.redraw();
    }
    if yes {
        st.end_now(k, tree);
    }
}

// ---- performance ---------------------------------------------------------------------------------

/// A line with the area below it. `top` is the value at the upper edge. New values come in at the right.
fn graph(ui: &mut Ui, r: Rect, values: &[f32], top: f32, color: Color, width: f32) {
    if values.is_empty() || r.h < 2.0 {
        return;
    }
    let step = r.w / (HISTORY - 1) as f32;
    let start = r.right() - step * (values.len() - 1) as f32;
    let at =
        |i: usize| point(start + i as f32 * step, r.bottom() - (values[i] / top.max(f32::MIN_POSITIVE)).clamp(0.0, 1.0) * (r.h - width));
    let line: Vec<Point> = (0..values.len()).map(at).collect();
    let mut area = line.clone();
    area.extend([point(r.right(), r.bottom()), point(start, r.bottom())]);
    ui.shape(&area, color.alpha(0.18));
    ui.polyline(&line, width, color);
}

struct Part {
    icon: Icon,
    name: String,
    short: String,
    values: Vec<f32>,
    /// A second line, such as what is sent.
    second: Vec<f32>,
    top: f32,
    unit: String,
    facts: Vec<(&'static str, String)>,
}

fn parts(st: &Tasks) -> Vec<Part> {
    let x = &*st.sample;
    let series = |of: &dyn Fn(&Sample) -> f32| -> Vec<f32> { st.history.iter().map(|x| of(x)).collect() };
    // The next round number above, so that the scale does not move all the time.
    let nice = |a: &[f32], b: &[f32]| {
        let most = a.iter().chain(b).copied().fold(0.0f32, f32::max).max(64.0 * 1024.0);
        1024f32.powf((most.log2() / 10.0).floor())
            * [1.0, 4.0, 16.0, 64.0, 256.0, 1024.0]
                .into_iter()
                .find(|m| most <= 1024f32.powf((most.log2() / 10.0).floor()) * m)
                .unwrap_or(1024.0)
    };
    let mut all = vec![
        Part {
            icon: Icon::DEVELOPER_BOARD,
            name: "Processor".into(),
            short: percent(x.cpu),
            values: series(&|x| x.cpu),
            second: vec![],
            top: 1.0,
            unit: "100 %".into(),
            facts: vec![
                ("Load", percent(x.cpu)),
                ("Speed", format!("{:.2} GHz", x.speed / 1000.0)),
                ("Logical processors", x.cores.len().to_string()),
                ("Processes", x.processes.len().to_string()),
                ("Threads", x.threads.to_string()),
                ("Handles", x.handles.to_string()),
                ("On since", duration_text(x.up)),
            ],
        },
        Part {
            icon: Icon::MEMORY,
            name: "Memory".into(),
            short: format!("{} of {}", size_text(x.memory_used), size_text(x.memory_total)),
            values: series(&|x| x.memory_used as f32 / x.memory_total.max(1) as f32),
            second: vec![],
            top: 1.0,
            unit: size_text(x.memory_total),
            facts: vec![
                ("In use", size_text(x.memory_used)),
                ("Free", size_text(x.memory_total.saturating_sub(x.memory_used))),
                ("Promised", format!("{} of {}", size_text(x.committed.0), size_text(x.committed.1))),
                ("File cache", size_text(x.cached)),
            ],
        },
    ];
    for d in &x.disks {
        let of = |x: &Sample, f: &dyn Fn(&monet_platform::processes::Disk) -> f32| x.disks.iter().find(|o| o.name == d.name).map_or(0.0, f);
        all.push(Part {
            icon: Icon::HARD_DRIVE,
            // "0 C: D:"
            name: format!("Disk {}", d.name.split_once(' ').map_or(&*d.name, |n| n.1)),
            short: format!("{}, {}", percent(d.busy), rate(d.read + d.written)),
            values: series(&|x| of(x, &|d| d.busy)),
            second: vec![],
            top: 1.0,
            unit: "100 % of the time".into(),
            facts: vec![("Busy", percent(d.busy)), ("Reads", rate(d.read)), ("Writes", rate(d.written))],
        });
    }
    let (down, up) = (series(&|x| x.network.0 as f32), series(&|x| x.network.1 as f32));
    let top = nice(&down, &up);
    all.push(Part {
        icon: Icon::PUBLIC,
        name: "Network".into(),
        short: format!("\u{2193} {}  \u{2191} {}", rate(x.network.0), rate(x.network.1)),
        values: down,
        second: up,
        top,
        unit: rate(f64::from(top)),
        facts: vec![("Received", rate(x.network.0)), ("Sent", rate(x.network.1))],
    });
    all.push(Part {
        icon: Icon::MONITOR,
        name: "Graphics".into(),
        short: percent(x.gpu),
        values: series(&|x| x.gpu),
        second: vec![],
        top: 1.0,
        unit: "100 %".into(),
        facts: vec![("Load of the busiest part", percent(x.gpu)), ("Own memory in use", size_text(x.gpu_memory))],
    });
    all
}

fn performance(ui: &mut Ui, st: &mut Tasks, mut area: Rect) {
    let s = ui.s;
    let parts = parts(st);
    st.shown = st.shown.min(parts.len() - 1);
    let list = area.cut_left(232.0);
    ui.scroll(id("tasks-parts"), list, parts.len() as f32 * 88.0, |ui, mut c| {
        for (i, part) in parts.iter().enumerate() {
            let r = c.cut_top(80.0);
            c.cut_top(8.0);
            let on = st.shown == i;
            let resp = ui.interact(id(("part", &part.name)), r, Sense::CLICK, Info::toggle(Role::Tab, &part.name, on));
            let fill = if s.dark { s.surface_container } else { s.surface_bright };
            ui.fill(r, shape::L, if on { s.secondary_container } else { fill });
            ui.state_layer(&resp, r, shape::L, s.on_surface);
            let mut inner = r.inset(12.0);
            let picture = inner.cut_left(64.0).centered(64.0, 44.0);
            ui.with_shape(picture, shape::S, |ui| {
                ui.fill(picture, 0.0, s.surface_container_highest);
                graph(ui, picture, &part.values, part.top, s.primary, 1.5);
            });
            inner.cut_left(12.0);
            let color = if on { s.on_secondary_container } else { s.on_surface };
            ui.text(inner.cut_top(26.0), &part.name, text::TITLE_SMALL, color, Align::Start);
            ui.text(inner.cut_top(22.0), &part.short, text::BODY_SMALL, s.on_surface_variant, Align::Start);
            if resp.clicked {
                st.shown = i;
                ui.redraw();
            }
        }
    });
    area.cut_left(12.0);
    card(ui, area);
    let mut inner = area.inset(24.0);
    let part = &parts[st.shown];
    let mut head = inner.cut_top(36.0);
    ui.icon(head.cut_left(28.0), part.icon, 26.0, 1.0, s.primary);
    head.cut_left(12.0);
    let cpu = st.shown == 0;
    if cpu {
        let now = usize::from(st.prefs.cores);
        if let Some(i) = ui.choice(id("tasks-cores"), head.cut_right(200.0), &["Together", "Each one"], now) {
            st.prefs.cores = i == 1;
            ui.redraw();
        }
    }
    let name = ui.text(head, &part.name, text::HEADLINE_SMALL, s.on_surface, Align::Start);
    if cpu {
        head.cut_left(name + 16.0);
        ui.text(rect(head.x, head.y + 4.0, head.w, head.h), &st.processor, text::BODY_MEDIUM, s.on_surface_variant, Align::Start);
    }
    inner.cut_top(16.0);
    let facts = inner.cut_bottom(((part.facts.len() as f32) / 4.0).ceil() * 60.0);
    inner.cut_bottom(12.0);
    let labels = inner.cut_top(20.0);
    let span = if st.prefs.every == 0 {
        String::new()
    } else {
        format!("The last {}", duration_text(Duration::from_millis(u64::from(st.prefs.every) * HISTORY as u64)))
    };
    ui.text(labels, &span, text::LABEL_MEDIUM, s.on_surface_variant, Align::Start);
    ui.text(labels, &part.unit, text::LABEL_MEDIUM, s.on_surface_variant, Align::End);
    let frame = |ui: &mut Ui, r: Rect, values: &[f32], second: &[f32], top: f32| {
        ui.with_shape(r, shape::M, |ui| {
            ui.fill(r, 0.0, s.surface_container_highest.alpha(0.5));
            for i in 1..4 {
                ui.fill(rect(r.x, r.y + r.h * i as f32 / 4.0, r.w, 1.0), 0.0, s.outline_variant.alpha(0.5));
            }
            graph(ui, r, values, top, s.primary, 2.0);
            graph(ui, r, second, top, s.tertiary, 2.0);
        });
    };
    let cores = st.sample.cores.len();
    if cpu && st.prefs.cores && cores > 1 {
        let across = ((cores as f32 * inner.w / inner.h.max(1.0) / 1.6).sqrt().round() as usize).clamp(1, cores);
        let down = cores.div_ceil(across);
        let (w, h) = ((inner.w + 8.0) / across as f32, (inner.h + 8.0) / down as f32);
        for i in 0..cores {
            let r = rect(inner.x + (i % across) as f32 * w, inner.y + (i / across) as f32 * h, w - 8.0, h - 8.0);
            let values: Vec<f32> = st.history.iter().map(|x| x.cores.get(i).copied().unwrap_or(0.0)).collect();
            frame(ui, r, &values, &[], 1.0);
        }
    } else {
        frame(ui, inner, &part.values, &part.second, part.top);
    }
    let w = facts.w / 4.0;
    for (i, (name, value)) in part.facts.iter().enumerate() {
        let r = rect(facts.x + (i % 4) as f32 * w, facts.y + (i / 4) as f32 * 60.0, w - 12.0, 60.0);
        ui.text(rect(r.x, r.y + 8.0, r.w, 18.0), name, text::LABEL_MEDIUM, s.on_surface_variant, Align::Start);
        ui.text(rect(r.x, r.y + 26.0, r.w, 26.0), value, text::TITLE_MEDIUM, s.on_surface, Align::Start);
    }
}

// ---- the other lists -----------------------------------------------------------------------------

/// A list with an icon, two texts and one at the right. Returns what was clicked with which button.
fn table(
    ui: &mut Ui,
    icons: &mut Icons,
    name: &str,
    mut area: Rect,
    count: usize,
    row: impl Fn(usize) -> (Option<PathBuf>, Icon, String, String, String, bool),
) -> Option<(usize, Rect)> {
    const HIGH: f32 = 56.0;
    let s = ui.s;
    card(ui, area);
    area = area.inset(8.0);
    let mut chosen = None;
    ui.scroll(id(name), area, count as f32 * HIGH, |ui, c| {
        let first = ((area.y - c.y) / HIGH).max(0.0) as usize;
        for i in first..count.min(first + (area.h / HIGH) as usize + 2) {
            let r = rect(c.x, c.y + i as f32 * HIGH, c.w - 12.0, HIGH);
            let (path, icon, title, sub, right, bright) = row(i);
            let resp = ui.interact(id((name, i)), r, Sense::CLICK, Info::button(&title));
            ui.state_layer(&resp, r, shape::M, s.on_surface);
            let mut inner = r.inset_xy(16.0, 0.0);
            let face = inner.cut_left(28.0).centered(28.0, 28.0);
            if !path.is_some_and(|p| icons.draw(ui, &IconSource::Path(p), face, 0.0, true)) {
                ui.icon(face, icon, 22.0, 0.0, s.on_surface_variant);
            }
            inner.cut_left(16.0);
            let w = ui.gfx.measure(&right, text::LABEL_LARGE) + 16.0;
            ui.text(inner.cut_right(w), &right, text::LABEL_LARGE, if bright { s.primary } else { s.on_surface_variant }, Align::End);
            ui.text(rect(inner.x, inner.y + 7.0, inner.w, 22.0), &title, text::BODY_LARGE, s.on_surface, Align::Start);
            ui.text(rect(inner.x, inner.y + 29.0, inner.w, 18.0), &sub, text::BODY_SMALL, s.on_surface_variant, Align::Start);
            if resp.clicked || resp.right_clicked {
                chosen = Some((i, r));
            }
        }
    });
    chosen
}

fn note(ui: &mut Ui, area: &mut Rect, words: &str, button: Option<(&str, &str)>) {
    let mut r = area.cut_top(48.0);
    area.cut_top(4.0);
    if let Some((label, target)) = button {
        let w = ui.button_width(label, true);
        let at = r.cut_right(w).centered(w, 40.0);
        if ui.button(id(("note", label)), at, label, Some(Icon::OPEN_IN_NEW), Emphasis::Tonal).clicked {
            let target = target.to_owned();
            std::thread::spawn(move || apps::open(&target));
        }
        r.cut_right(12.0);
    }
    ui.text(r.inset_xy(4.0, 0.0), words, text::BODY_MEDIUM, ui.s.on_surface_variant, Align::Start);
}

fn startup_page(ui: &mut Ui, st: &mut Tasks, mut area: Rect) {
    note(
        ui,
        &mut area,
        "What starts when you sign in. Windows switches it on and off.",
        Some(("Change in Windows", "ms-settings:startupapps")),
    );
    let list = st.lists.lock().unwrap_or_else(PoisonError::into_inner).startup.clone();
    let chosen = table(ui, &mut st.icons, "startup-list", area, list.len(), |i| {
        let e = &list[i];
        let sub = if e.all_users { format!("For all users \u{2013} {}", e.command) } else { e.command.clone() };
        (e.program.clone(), Icon::BOLT, e.name.clone(), sub, if e.on { "On".into() } else { "Off".into() }, e.on)
    });
    if let Some((i, r)) = chosen {
        let e = &list[i];
        let mut group = vec![item(Icon::CONTENT_COPY, "Copy command", Act::Copy(e.command.clone()))];
        if let Some(path) = &e.program {
            group.push(item(Icon::FOLDER_OPEN, "Show in folder", Act::Folder(path.clone())));
        }
        st.menu = Some(Menu { at: ui.pointer().unwrap_or(r.center()), groups: vec![group] });
        ui.redraw();
    }
}

fn services_page(ui: &mut Ui, st: &mut Tasks, mut area: Rect) {
    note(ui, &mut area, "Starting and stopping needs the rights of an administrator.", Some(("Services of Windows", "services.msc")));
    let list = st.lists.lock().unwrap_or_else(PoisonError::into_inner).services.clone();
    let search = st.search.trim().to_lowercase();
    let found: Vec<&Service> = list
        .iter()
        .filter(|e| e.title.to_lowercase().contains(&search) || e.name.to_lowercase().contains(&search) || e.pid.to_string() == search)
        .collect();
    let chosen = table(ui, &mut st.icons, "services-list", area, found.len(), |i| {
        let e = found[i];
        let state = match e.state {
            ServiceState::Running => "Runs",
            ServiceState::Stopped => "Stopped",
            ServiceState::Paused => "Paused",
            ServiceState::Changing => "Changes",
        };
        let sub = if e.pid == 0 { e.name.clone() } else { format!("{} \u{2013} process {}", e.name, e.pid) };
        (None, Icon::DNS, e.title.clone(), sub, state.into(), e.state == ServiceState::Running)
    });
    if let Some((i, r)) = chosen {
        let e = found[i];
        let mut change = vec![];
        if e.state == ServiceState::Stopped {
            change.push(item(Icon::PLAY_ARROW, "Start", Act::Service(e.name.clone(), true)));
        } else if e.can_stop {
            change.push(item(Icon::BLOCK, "Stop", Act::Service(e.name.clone(), false)));
        }
        let copy = vec![item(Icon::CONTENT_COPY, "Copy name", Act::Copy(e.name.clone()))];
        st.menu = Some(Menu { at: ui.pointer().unwrap_or(r.center()), groups: vec![change, copy] });
        ui.redraw();
    }
}

fn connections_page(ui: &mut Ui, st: &mut Tasks, mut area: Rect) {
    note(ui, &mut area, "Which program talks to which computer. Monet looks nothing up, so there are only addresses.", None);
    let list = st.lists.lock().unwrap_or_else(PoisonError::into_inner).connections.clone();
    let sample = st.sample.clone();
    let by_pid: HashMap<u32, &Process> = sample.processes.iter().map(|p| (p.pid, p)).collect();
    let name = |c: &Connection| by_pid.get(&c.pid).map_or(format!("Process {}", c.pid), |p| p.facts.title.clone());
    let address = |a: &(std::net::IpAddr, u16)| std::net::SocketAddr::new(a.0, a.1).to_string();
    let search = st.search.trim().to_lowercase();
    let found: Vec<&Connection> = list
        .iter()
        .filter(|c| {
            let places = format!("{} {}", address(&c.local), c.remote.as_ref().map(address).unwrap_or_default());
            search.is_empty() || name(c).to_lowercase().contains(&search) || places.contains(&search) || c.pid.to_string() == search
        })
        .collect();
    let chosen = table(ui, &mut st.icons, "connections-list", area, found.len(), |i| {
        let c = found[i];
        let kind = if c.tcp { "TCP" } else { "UDP" };
        let sub = match &c.remote {
            Some(remote) => format!("{kind}  {} \u{2192} {}", address(&c.local), address(remote)),
            None => format!("{kind}  {}", address(&c.local)),
        };
        let path = by_pid.get(&c.pid).and_then(|p| p.facts.path.clone());
        (path, Icon::PUBLIC, format!("{} ({})", name(c), c.pid), sub, c.state.to_owned(), c.state == "Connected")
    });
    if let Some((i, r)) = chosen {
        let c = found[i];
        let mut copy = vec![item(Icon::CONTENT_COPY, "Copy own address", Act::Copy(address(&c.local)))];
        if let Some(remote) = &c.remote {
            copy.push(item(Icon::CONTENT_COPY, "Copy other address", Act::Copy(address(remote))));
        }
        let ends = by_pid.get(&c.pid).map(|p| item(Icon::BLOCK, "End the program", Act::End(key(p)))).into_iter().collect();
        st.menu = Some(Menu { at: ui.pointer().unwrap_or(r.center()), groups: vec![copy, ends] });
        ui.redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monet_platform::processes::Facts;

    fn process(pid: u32, parent: u32, name: &str, cpu: f32) -> Process {
        Process {
            pid,
            parent,
            created: i64::from(pid),
            session: 1,
            facts: Arc::new(Facts {
                name: format!("{name}.exe"),
                title: name.into(),
                path: Some(PathBuf::from(format!(r"C:\{name}.exe"))),
            }),
            cpu,
            memory: 10,
            committed: 10,
            io: 0.0,
            gpu: 0.0,
            threads: 1,
            handles: 1,
            priority: 8,
            suspended: false,
            hung: false,
            windows: vec![],
        }
    }

    #[test]
    fn programs_are_one_line_with_the_sum_of_their_processes() {
        // A browser with two processes of its own, and one that a shell has started.
        let all = [process(1, 0, "shell", 0.1), process(2, 1, "browser", 0.1), process(3, 2, "browser", 0.3), process(4, 3, "tool", 0.2)];
        let shown = |prefs: &Prefs, search: &str, open: &[Key]| -> Vec<(u32, u8, usize)> {
            let open = open.iter().copied().collect();
            lines(&all, prefs, search, &open).iter().map(|l| (all[l.index].pid, l.depth, l.below)).collect()
        };
        let mut prefs = Prefs::default();
        assert_eq!(shown(&prefs, "", &[]), [(2, 0, 1), (4, 0, 0), (1, 0, 0)]);
        assert_eq!(shown(&prefs, "", &[(2, 2)]), [(2, 0, 1), (3, 1, 0), (2, 1, 0), (4, 0, 0), (1, 0, 0)]);
        assert_eq!(shown(&prefs, "TOOL", &[]), [(4, 0, 0)]);
        assert!((lines(&all, &prefs, "", &HashSet::new())[0].cpu - 0.4).abs() < 1e-6);
        prefs.mode = Mode::Tree;
        assert_eq!(shown(&prefs, "", &[]), [(1, 0, 1), (2, 1, 1), (3, 2, 1), (4, 3, 0)]);
        assert_eq!(shown(&prefs, "", &[(2, 2)]), [(1, 0, 1), (2, 1, 1)]);
        prefs.mode = Mode::List;
        prefs.sort = Column::Name;
        assert_eq!(shown(&prefs, "", &[]).iter().map(|l| l.0).collect::<Vec<_>>(), [2, 3, 1, 4]);
        // A number that was given to another process: the older one is no child.
        let odd = [process(5, 9, "old", 0.0), process(9, 5, "new", 0.0)];
        assert_eq!(lines(&odd, &Prefs { mode: Mode::Tree, ..Prefs::default() }, "", &HashSet::new()).len(), 2);
    }

    #[test]
    fn preferences_survive_the_file() {
        let p = Prefs { mode: Mode::Tree, hidden: vec![Column::Pid], every: 3000, ..Default::default() };
        assert_eq!(toml::from_str::<Prefs>(&toml::to_string(&p).unwrap()).unwrap(), p);
    }

    #[test]
    fn small_loads_have_a_decimal() {
        assert_eq!((percent(0.0), percent(0.034), percent(0.5)), ("0 %".into(), "3.4 %".into(), "50 %".into()));
    }
}
