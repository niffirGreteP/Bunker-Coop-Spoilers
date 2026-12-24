//! The window: settings on the left, the spoiler on the right (an overview and one tab per map,
//! each with a list and a top-down plot of where things are).

use crate::data::*;
use crate::report;
use crate::save::{self, LoggedWorld};
use crate::settings::*;
use crate::sim::{self, Spoiler};
use eframe::egui::{self, Color32, Pos2, RichText, Sense, Stroke, Vec2};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// The full window, and the small one it starts as until a seed is chosen.
const FULL_SIZE: Vec2 = Vec2::new(1400.0, 900.0);
const LAUNCHER_SIZE: Vec2 = Vec2::new(480.0, 320.0);

pub fn run(seed: Option<String>) -> anyhow::Result<()> {
    // a seed on the command line goes straight to the full window
    let expanded = seed.is_some();
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(if expanded { FULL_SIZE } else { LAUNCHER_SIZE })
            .with_title("Bunker Co-op seed spoiler"),
        centered: true,
        ..Default::default()
    };
    eframe::run_native("bunker-spoiler", opts, Box::new(move |cc| {
        // the colors are made for a dark background: don't follow a light system theme
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        let mut app = App::new();
        app.expanded = expanded;
        if let Some(s) = seed {
            app.seed_text = s;
        }
        Ok(Box::new(app))
    }))
        .map_err(|e| anyhow::anyhow!("{e}"))
}

type LoadResult = Arc<Mutex<Option<Result<GameData, String>>>>;

enum Load {
    Idle,
    Loading(Arc<Mutex<String>>, LoadResult),
    Failed(String),
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Overview,
    Map(usize),
}

/// Display order of item types: the keys first, then the randomizer's order.
const ITEM_ORDER: [usize; NT] = {
    let mut o = [T_COMMSKEY, T_FUSE, T_POCKETBAG, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let (mut i, mut t) = (3, 0);
    while t < NT {
        if t != T_COMMSKEY && t != T_FUSE && t != T_POCKETBAG {
            o[i] = t;
            i += 1;
        }
        t += 1;
    }
    o
};

/// Which marks the map and the list show.
#[derive(Clone, Copy)]
struct Layers {
    items: [bool; NT],
    /// Grenade, gas, fire, and traps of unknown kind.
    traps: [bool; 4],
    /// By `sim::PROP_TYPES` index.
    props: [bool; 3],
    corpses: bool,
    locker: bool,
    /// Feeding spots rats use in this world.
    rat_feeds: bool,
}

impl Layers {
    fn all(on: bool) -> Layers {
        Layers { items: [on; NT], traps: [on; 4], props: [on; 3], corpses: on, locker: on, rat_feeds: on }
    }

    fn trap(&self, t: &sim::TrapOut) -> bool {
        self.traps[t.kind.unwrap_or(3)]
    }
}

struct App {
    folder: String,
    /// The full window; until then the small launcher (seed box and log list).
    expanded: bool,
    /// A seed was chosen in the launcher: grow into the full window once it is worked out.
    want_open: bool,
    /// Open the folder picker once the window is up (the game wasn't found at start).
    auto_browse: bool,
    /// Why the last picked folder wasn't accepted.
    folder_msg: Option<String>,
    load: Load,
    gd: Option<Arc<GameData>>,
    seed_text: String,
    preset: usize,
    settings: Option<Settings>,
    ngp: bool,
    spoiler: Option<Spoiler>,
    dirty: bool,
    tab: Tab,
    search: String,
    show: Layers,
    logged: Vec<LoggedWorld>,
    status: String,
    zoom: f32,
    pan: Vec2,
    highlight: Option<String>,
    save_path: String,
    check_result: Vec<String>,
}

impl App {
    fn new() -> App {
        let folder = find_game_folder().map(|p| p.display().to_string()).unwrap_or_default();
        let mut a = App {
            expanded: false,
            want_open: false,
            auto_browse: folder.is_empty(),
            folder_msg: None,
            folder,
            load: Load::Idle,
            gd: None,
            seed_text: String::new(),
            preset: 4,
            settings: None,
            ngp: true,
            spoiler: None,
            dirty: false,
            tab: Tab::Overview,
            search: String::new(),
            show: Layers::all(true),
            logged: vec![],
            status: String::new(),
            zoom: 1.0,
            pan: Vec2::ZERO,
            highlight: None,
            save_path: String::new(),
            check_result: vec![],
        };
        if !a.folder.is_empty() {
            a.start_load();
        }
        a
    }

    fn start_load(&mut self) {
        let mut root = PathBuf::from(self.folder.trim());
        // a Steam library or steamapps folder that holds the game will do
        if let Some(g) = resolve_game_folder(&root) {
            root = g;
            self.folder = root.display().to_string();
        }
        self.logged = save::worlds_from_logs(&root);
        let progress = Arc::new(Mutex::new("Starting".to_string()));
        let result: LoadResult = Arc::new(Mutex::new(None));
        let (p, r) = (progress.clone(), result.clone());
        std::thread::spawn(move || {
            // a crash while loading is reported, not left as an endless spinner
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                GameData::load(&root, &|m| *p.lock().unwrap_or_else(|e| e.into_inner()) = m.to_string()).map_err(|e| format!("{e:#}"))
            }))
            .unwrap_or_else(|e| {
                let why = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                Err(format!("the loader crashed: {why}"))
            });
            *r.lock().unwrap_or_else(|e| e.into_inner()) = Some(res);
            // the loading scratch space is all freed by now: give it back
            crate::mem::release();
        });
        self.load = Load::Loading(progress, result);
        self.gd = None;
        self.spoiler = None;
    }

    fn poll_load(&mut self) {
        let Load::Loading(_, r) = &self.load else { return };
        let done = r.lock().unwrap_or_else(|e| e.into_inner()).take();
        match done {
            Some(Ok(gd)) => {
                if self.settings.is_none() {
                    self.settings = Some(Settings::preset(&gd.cfg, self.preset, self.ngp));
                }
                self.gd = Some(Arc::new(gd));
                self.load = Load::Idle;
                self.dirty = true;
            }
            Some(Err(e)) => self.load = Load::Failed(e),
            None => {}
        }
    }

    fn regenerate(&mut self) {
        self.dirty = false;
        let (Some(gd), Some(st)) = (&self.gd, &mut self.settings) else { return };
        st.new_game_plus = self.ngp;
        let txt = self.seed_text.trim();
        if txt.is_empty() {
            self.spoiler = None;
            self.status = "Enter a world seed.".into();
            return;
        }
        match txt.parse::<i64>() {
            Ok(s) if s >= i32::MIN as i64 && s <= i32::MAX as i64 => {
                let t = std::time::Instant::now();
                self.spoiler = Some(sim::generate(gd, st, s as i32));
                self.status = format!("Seed {s} worked out in {:.0} ms.", t.elapsed().as_secs_f64() * 1000.0);
                self.check_result.clear();
            }
            _ => {
                self.spoiler = None;
                self.status = "The seed must be a whole number.".into();
            }
        }
    }

    fn apply_logged(&mut self, w: &LoggedWorld) {
        self.seed_text = w.seed.to_string();
        if let Some(n) = w.new_game_plus {
            self.ngp = n;
        }
        if let Some(gd) = &self.gd {
            if let Some(s) = w.settings.as_ref().and_then(|s| Settings::from_id_list(&gd.cfg, s, self.ngp).ok()) {
                self.preset = s.matching_preset(&gd.cfg).unwrap_or(usize::MAX);
                self.settings = Some(s);
            } else if let Some(d) = w.difficulty {
                // the mod's difficulty number counts from Easy (0) to Very Hard (3)
                self.preset = ((d + 1) as usize).min(4);
                self.settings = Some(Settings::preset(&gd.cfg, self.preset, self.ngp));
            }
        }
        self.dirty = true;
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_load();
        if matches!(self.load, Load::Loading(..)) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        }
        if self.dirty {
            self.regenerate();
        }
        // the game wasn't found at start: open the picker once the window is showing
        if self.auto_browse {
            if ui.ctx().cumulative_frame_nr() >= 2 {
                self.auto_browse = false;
                self.browse();
            } else {
                ui.ctx().request_repaint();
            }
        }
        if !self.expanded {
            if self.want_open && self.spoiler.is_some() {
                self.expand(ui.ctx());
            } else {
                egui::CentralPanel::default_margins().show(ui, |ui| self.launcher(ui));
                return;
            }
        }

        egui::Panel::left("settings").resizable(true).default_size(330.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| self.settings_panel(ui));
        });
        egui::CentralPanel::default_margins().show(ui, |ui| self.main_panel(ui));
    }
}

// ----------------------------------------------------------------------------------------------
// The launcher: the small window the app opens as, with only what it takes to pick a seed

impl App {
    fn launcher(&mut self, ui: &mut egui::Ui) {
        if self.gd.is_none() && !matches!(self.load, Load::Loading(..)) {
            self.folder_prompt(ui);
            return;
        }
        ui.vertical_centered(|ui| {
            ui.add_space(16.0);
            ui.heading("Bunker Co-op seed spoiler");
            ui.label(RichText::new("Where everything is in a Bunker Co-op world").weak());
            ui.add_space(20.0);
            if let Load::Loading(p, _) = &self.load {
                let msg = p.lock().unwrap_or_else(|e| e.into_inner()).clone();
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!("Reading the game files: {msg}"));
                });
                return;
            }

            ui.label("World seed");
            let mut open = false;
            ui.horizontal(|ui| {
                let w = 220.0;
                ui.add_space((ui.available_width() - w - 70.0).max(0.0) / 2.0);
                let r = ui.add(egui::TextEdit::singleline(&mut self.seed_text).hint_text("e.g. 31904").desired_width(w));
                if ui.ctx().cumulative_frame_nr() < 2 {
                    r.request_focus();
                }
                if r.changed() {
                    self.dirty = true;
                    self.want_open = false;
                }
                open |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                open |= ui.add_enabled(!self.seed_text.trim().is_empty(), egui::Button::new("Open")).clicked();
            });
            if open {
                self.want_open = true;
                self.dirty = true;
                ui.ctx().request_repaint();
            }
            // a seed that can't be worked out says why
            if self.want_open && self.spoiler.is_none() && !self.status.is_empty() {
                ui.colored_label(Color32::LIGHT_RED, self.status.as_str());
            }

            ui.add_space(14.0);
            if self.logged.is_empty() {
                ui.label(RichText::new("No games in BunkerCoop.log yet: once you've played one, it can be picked here.").small().weak());
            } else {
                ui.label(RichText::new("or").weak());
                ui.add_space(4.0);
                if let Some(w) = self.logged_menu(ui, "Pick a game from BunkerCoop.log…") {
                    self.apply_logged(&w);
                    self.want_open = true;
                    ui.ctx().request_repaint();
                }
            }

            ui.add_space(18.0);
            let preset = if self.preset < PRESETS.len() { PRESETS[self.preset] } else { "Custom" };
            let ngp = if self.ngp { ", New Game+" } else { "" };
            ui.label(RichText::new(format!("Difficulty: {preset}{ngp}. A game from the log brings its own; you can change it in the full window.")).small().weak());
        });
    }

    /// Grow into the full window (centered where the system lets the app place it).
    fn expand(&mut self, ctx: &egui::Context) {
        self.expanded = true;
        self.want_open = false;
        let monitor = ctx.input(|i| i.viewport().monitor_size);
        let size = monitor.map(|m| FULL_SIZE.min(m * 0.92)).unwrap_or(FULL_SIZE);
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
        if let Some(m) = monitor {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(((m - size) / 2.0).to_pos2()));
        }
    }

    /// The games found in BunkerCoop.log, newest first; returns the one picked.
    fn logged_menu(&self, ui: &mut egui::Ui, title: &str) -> Option<LoggedWorld> {
        let mut picked = None;
        egui::ComboBox::from_id_salt("logged").selected_text(title).width(300.0).show_ui(ui, |ui| {
            for w in self.logged.iter().rev() {
                let d = match w.difficulty {
                    Some(d) => PRESETS[((d + 1).max(0) as usize).min(4)].to_string(),
                    None => "?".into(),
                };
                let ngp = if w.new_game_plus == Some(true) { ", NG+" } else { "" };
                if ui.selectable_label(false, format!("{}  ({d}{ngp}) — {}", w.seed, w.source)).clicked() {
                    picked = Some(w.clone());
                }
            }
        });
        picked
    }
}

// ----------------------------------------------------------------------------------------------
// Left: seed, difficulty, export, game folder

impl App {
    fn settings_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("World");
        ui.add_space(4.0);
        ui.label("World seed");
        let r = ui.add(egui::TextEdit::singleline(&mut self.seed_text).hint_text("e.g. 31904").desired_width(f32::INFINITY));
        if r.changed() {
            self.dirty = true;
        }
        if !self.logged.is_empty() {
            ui.add_space(4.0);
            if let Some(w) = self.logged_menu(ui, "Games from BunkerCoop.log…") {
                self.apply_logged(&w);
            }
        }

        ui.add_space(10.0);
        ui.heading("Difficulty");
        let Some(gd) = self.gd.clone() else {
            ui.label(if matches!(self.load, Load::Loading(..)) { "(loading the game data)" } else { "(no game data yet)" });
            self.folder_ui(ui);
            return;
        };
        let cfg = &gd.cfg;
        let preset_name = if self.preset < PRESETS.len() { PRESETS[self.preset] } else { "Custom" };
        let mut chosen = None;
        egui::ComboBox::from_id_salt("preset").selected_text(preset_name).show_ui(ui, |ui| {
            for (i, p) in PRESETS.iter().enumerate() {
                if ui.selectable_label(self.preset == i, *p).clicked() {
                    chosen = Some(i);
                }
            }
        });
        if let Some(i) = chosen {
            self.preset = i;
            self.settings = Some(Settings::preset(cfg, i, self.ngp));
            self.dirty = true;
        }
        if ui.checkbox(&mut self.ngp, "New Game+").changed() {
            self.dirty = true;
        }
        ui.label(RichText::new("Your runs so far were Very Hard with New Game+ on.").small().weak());

        ui.add_space(6.0);
        egui::CollapsingHeader::new("Settings that change the layout").default_open(false).show(ui, |ui| {
            let st = self.settings.as_mut().unwrap();
            let mut changed = false;
            egui::Grid::new("custom").num_columns(2).striped(true).show(ui, |ui| {
                for id in RELEVANT {
                    let Some(e) = cfg.difficulty.iter().find(|e| e.id == id) else { continue };
                    ui.label(&e.name);
                    let cur = st.sel(id);
                    let cur_name = e.values.iter().find(|v| v.id == cur).map(|v| v.name.clone()).unwrap_or_else(|| cur.to_string());
                    egui::ComboBox::from_id_salt(("set", id)).selected_text(cur_name).show_ui(ui, |ui| {
                        for v in &e.values {
                            if ui.selectable_label(v.id == cur, &v.name).clicked() {
                                st.selected.insert(id, v.id);
                                changed = true;
                            }
                        }
                    });
                    ui.end_row();
                }
            });
            if changed {
                self.preset = st.matching_preset(cfg).unwrap_or(usize::MAX);
                self.dirty = true;
            }
            ui.add_space(4.0);
            ui.label(RichText::new(format!("Settings list (as in BunkerCoop.log):\n{}", st.id_list(cfg))).small().monospace());
        });

        ui.add_space(10.0);
        ui.heading("Export");
        ui.horizontal(|ui| {
            if ui.add_enabled(self.spoiler.is_some(), egui::Button::new("Copy spoiler log")).clicked() {
                if let (Some(sp), Some(st)) = (&self.spoiler, &self.settings) {
                    ui.ctx().copy_text(report::text(&gd, st, sp));
                    self.status = "Spoiler log copied to the clipboard.".into();
                }
            }
            if ui.add_enabled(self.spoiler.is_some(), egui::Button::new("Save as text file")).clicked() {
                if let (Some(sp), Some(st)) = (&self.spoiler, &self.settings) {
                    let dir = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from("."));
                    let path = dir.join(format!("bunker-spoiler-{}.txt", sp.seed));
                    self.status = match std::fs::write(&path, report::text(&gd, st, sp)) {
                        Ok(()) => format!("Saved {}", path.display()),
                        Err(e) => format!("Couldn't save {}: {e}", path.display()),
                    };
                }
            }
        });

        ui.add_space(10.0);
        egui::CollapsingHeader::new("Check against a saved game").show(ui, |ui| {
            ui.label(RichText::new("Path of a .sav from a game on this seed: compares what the save has switched on or off with the prediction.").small().weak());
            ui.add(egui::TextEdit::singleline(&mut self.save_path).hint_text("/path/to/AutoSave_….sav").desired_width(f32::INFINITY));
            if ui.add_enabled(self.spoiler.is_some(), egui::Button::new("Check")).clicked() {
                self.check_result.clear();
                match save::read_save(std::path::Path::new(self.save_path.trim().trim_matches('"'))) {
                    Ok(sv) => {
                        if let (Some(ws), Some(sp)) = (sv.world_seed, &self.spoiler) {
                            if ws != sp.seed {
                                self.check_result.push(format!("Note: that save's world seed is {ws}, not {}.", sp.seed));
                            }
                        }
                        for c in save::check(self.spoiler.as_ref().unwrap(), &sv) {
                            self.check_result.push(format!("{}: {}/{} agree", map_display_name(&c.map), c.agree, c.compared));
                            for m in c.mismatches.iter().take(8) {
                                self.check_result.push(format!("    {m}"));
                            }
                        }
                    }
                    Err(e) => self.check_result.push(format!("{e:#}")),
                }
            }
            for l in &self.check_result {
                ui.label(RichText::new(l).monospace().small());
            }
        });

        ui.add_space(10.0);
        self.folder_ui(ui);
    }

    /// Ask for the game folder with the system's folder picker, and load it if it is the game's.
    fn browse(&mut self) {
        let mut d = rfd::FileDialog::new().set_title("Select the Amnesia The Bunker folder");
        if !self.folder.trim().is_empty() {
            d = d.set_directory(self.folder.trim());
        }
        let Some(p) = d.pick_folder() else { return };
        match resolve_game_folder(&p) {
            Some(g) => {
                self.folder = g.display().to_string();
                self.folder_msg = None;
                self.start_load();
            }
            None => {
                self.folder_msg = Some(format!(
                    "{} isn't the game folder. Pick the \"Amnesia The Bunker\" folder: in Steam, right-click the game, then Manage → Browse local files.",
                    p.display()
                ));
            }
        }
    }

    fn folder_ui(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("Game folder").default_open(self.gd.is_none()).show(ui, |ui| {
            ui.add(egui::TextEdit::singleline(&mut self.folder).desired_width(f32::INFINITY));
            ui.horizontal(|ui| {
                if ui.button("Load").clicked() {
                    self.start_load();
                }
                if ui.button("Browse…").clicked() {
                    self.browse();
                }
            });
            // without game data the main panel shows the message
            if let Some(m) = self.folder_msg.as_ref().filter(|_| self.gd.is_some()) {
                ui.colored_label(Color32::LIGHT_RED, m.as_str());
            }
            match &self.load {
                Load::Loading(p, _) => {
                    let msg = p.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(msg);
                    });
                }
                Load::Failed(e) if self.gd.is_some() => {
                    ui.colored_label(Color32::LIGHT_RED, e.as_str());
                }
                _ => {}
            }
            ui.label(RichText::new("Maps and config files are read from here; nothing is changed.").small().weak());
        });
    }
}

// ----------------------------------------------------------------------------------------------
// Right: overview and maps

fn type_color(t: usize) -> Color32 {
    match t {
        T_COMMSKEY => Color32::from_rgb(255, 60, 200),
        T_FUSE => Color32::from_rgb(255, 215, 0),
        T_POCKETBAG => Color32::from_rgb(0, 220, 255),
        T_BANDAGE | T_MEDKIT => Color32::from_rgb(90, 220, 90),
        2 | 3 => Color32::from_rgb(230, 140, 60),
        _ => {
            let h = (t as f32 * 0.137) % 1.0;
            egui::ecolor::Hsva::new(h, 0.45, 0.85, 1.0).into()
        }
    }
}

const WALL_COLOR: Color32 = Color32::from_rgb(135, 145, 160);
const TRAP_COLOR: Color32 = Color32::from_rgb(235, 60, 60);
const PROP_COLOR: Color32 = Color32::from_rgb(170, 120, 255);
const CORPSE_COLOR: Color32 = Color32::from_rgb(200, 200, 200);
const LOCKER_COLOR: Color32 = Color32::from_rgb(255, 255, 255);
const RAT_FEED_COLOR: Color32 = Color32::from_rgb(240, 150, 60);
const BRICK_COLOR: Color32 = Color32::from_rgb(215, 85, 70);

impl App {
    /// In place of the maps while there is no game data: what went wrong, and a way to pick the folder.
    fn folder_prompt(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * if self.expanded { 0.3 } else { 0.12 });
            match &self.load {
                Load::Failed(e) => {
                    ui.heading("Couldn't load the game data");
                    ui.colored_label(Color32::LIGHT_RED, e.as_str());
                }
                _ => {
                    ui.heading("Couldn't find Amnesia: The Bunker");
                    ui.label("Select the game's install folder. Its files are only read, never changed.");
                }
            }
            ui.add_space(8.0);
            if ui.add(egui::Button::new(RichText::new("Browse…").size(16.0)).min_size(Vec2::new(140.0, 32.0))).clicked() {
                self.browse();
            }
            if let Some(m) = &self.folder_msg {
                ui.add_space(6.0);
                ui.colored_label(Color32::LIGHT_RED, m.as_str());
            }
            ui.add_space(6.0);
            if self.expanded {
                ui.label(RichText::new("Or type the path under Game folder on the left.").small().weak());
            } else {
                // the launcher has no side panel: the path box goes here
                ui.label(RichText::new("Or type the path:").small().weak());
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 70.0).min(360.0);
                    ui.add_space((ui.available_width() - w - 60.0).max(0.0) / 2.0);
                    ui.add(egui::TextEdit::singleline(&mut self.folder).desired_width(w));
                    if ui.button("Load").clicked() {
                        self.start_load();
                    }
                });
            }
        });
    }

    fn main_panel(&mut self, ui: &mut egui::Ui) {
        if self.gd.is_none() && !matches!(self.load, Load::Loading(..)) {
            self.folder_prompt(ui);
            return;
        }
        let (Some(gd), Some(sp)) = (self.gd.clone(), self.spoiler.clone()) else {
            let msg = match &self.load {
                Load::Loading(p, _) => format!("Loading the game data: {}…", p.lock().unwrap_or_else(|e| e.into_inner())),
                Load::Failed(e) => format!("Couldn't load the game data:\n{e}\n\nSet the game folder on the left."),
                Load::Idle if self.gd.is_none() => "Set the game folder on the left (the Amnesia The Bunker install folder).".into(),
                Load::Idle if self.status.is_empty() => "Enter a world seed on the left.".into(),
                Load::Idle => self.status.clone(),
            };
            ui.centered_and_justified(|ui| ui.label(msg));
            return;
        };

        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.tab, Tab::Overview, RichText::new("Overview").strong());
            for (i, m) in sp.maps.iter().enumerate() {
                if m.items.is_empty() && m.traps.is_empty() && m.props.is_empty() && m.corpses.is_empty() && m.rats.is_empty() {
                    continue;
                }
                ui.selectable_value(&mut self.tab, Tab::Map(i), map_display_name(&m.name));
            }
            ui.separator();
            ui.label(RichText::new(&self.status).weak());
        });
        ui.separator();

        match self.tab {
            Tab::Overview => self.overview(ui, &sp),
            Tab::Map(i) => {
                if let (Some(mr), Some(md)) = (sp.maps.get(i), gd.maps.get(i)) {
                    self.map_view(ui, md, mr);
                }
            }
        }
    }

    fn goto(&mut self, sp: &Spoiler, map: &str, entity: &str) {
        if let Some(i) = sp.maps.iter().position(|m| m.name == map) {
            self.tab = Tab::Map(i);
            self.highlight = Some(entity.to_string());
            self.zoom = 1.0;
            self.pan = Vec2::ZERO;
        }
    }

    fn overview(&mut self, ui: &mut egui::Ui, sp: &Spoiler) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading(format!("World seed {}", sp.seed));
            ui.add_space(6.0);

            ui.label(RichText::new("Key items").strong().size(16.0));
            let mut rows: Vec<(String, String, String, String, String, Color32)> = vec![];
            if let Some((m, e, a)) = &sp.comms_key {
                let room = sp.map(m).and_then(|mr| mr.items.iter().find(|i| &i.entity == e)).map(|i| i.room.clone()).unwrap_or_default();
                rows.push(("Communications key".into(), m.clone(), room, e.clone(), format!("{e} — {a}'s note"), type_color(T_COMMSKEY)));
            }
            for t in [T_FUSE, T_POCKETBAG] {
                for m in &sp.maps {
                    for i in m.items.iter().filter(|i| i.ty == t) {
                        let note = if i.note.is_empty() { i.entity.clone() } else { format!("{} — {}", i.entity, i.note) };
                        rows.push((item_display_name(t).into(), m.name.clone(), i.room.clone(), i.entity.clone(), note, type_color(t)));
                    }
                }
            }
            let mut go = None;
            egui::Grid::new("key").num_columns(4).striped(true).spacing([16.0, 4.0]).show(ui, |ui| {
                for (what, map, room, ent, note, col) in &rows {
                    ui.colored_label(*col, what);
                    if ui.link(map_display_name(map)).on_hover_text("Show on the map").clicked() {
                        go = Some((map.clone(), ent.clone()));
                    }
                    ui.label(room);
                    ui.label(RichText::new(note).weak());
                    ui.end_row();
                }
            });
            if sp.fuses_needed > 0 {
                ui.label(format!(
                    "Fuses needed: {}.  Fuse boxes that start powered: {}.",
                    sp.fuses_needed,
                    if sp.fuse_boxes_powered.is_empty() { "none".to_string() } else { sp.fuse_boxes_powered.iter().map(|m| map_display_name(m)).collect::<Vec<_>>().join(", ") }
                ));
            }

            ui.add_space(12.0);
            ui.columns(2, |cols| {
                cols[0].label(RichText::new("Codes").strong().size(16.0));
                egui::Grid::new("codes").num_columns(3).striped(true).spacing([16.0, 3.0]).show(&mut cols[0], |ui| {
                    for c in &sp.codes {
                        ui.label(&c.name);
                        ui.label(RichText::new(format!("{:04}", c.code)).monospace().strong().size(15.0));
                        let holder = sp
                            .maps
                            .iter()
                            .flat_map(|m| m.corpses.iter().map(move |cc| (m, cc)))
                            .find(|(_, cc)| !c.dogtag_file.is_empty() && cc.dogtag_file == c.dogtag_file);
                        match holder {
                            Some((m, cc)) => ui.label(RichText::new(format!("dog tag on {} ({}, {})", cc.name, map_display_name(&m.name), cc.room)).weak()),
                            None => ui.label(""),
                        };
                        ui.end_row();
                    }
                });

                cols[1].label(RichText::new("Lockers").strong().size(16.0));
                egui::Grid::new("lockers").num_columns(3).striped(true).spacing([16.0, 3.0]).show(&mut cols[1], |ui| {
                    for l in &sp.lockers {
                        ui.label(&l.name);
                        if ui.link(map_display_name(&l.level)).clicked() {
                            go = Some((l.level.clone(), format!("locker:{}", l.name)));
                        }
                        ui.label(format!("{}  ({})", l.room, l.area));
                        ui.end_row();
                    }
                    for h in &sp.hub_lockers {
                        ui.label(h);
                        ui.label("Officer Hub");
                        ui.label(RichText::new("not moved").weak());
                        ui.end_row();
                    }
                });
            });

            ui.add_space(12.0);
            ui.label(RichText::new("Items per map").strong().size(16.0));
            let maps: Vec<_> = sp.maps.iter().filter(|m| !m.items.is_empty()).collect();
            egui::Grid::new("counts").striped(true).spacing([10.0, 3.0]).show(ui, |ui| {
                ui.label("");
                for m in &maps {
                    ui.label(RichText::new(map_display_name(&m.name)).strong());
                }
                ui.end_row();
                for t in 0..NT {
                    if maps.iter().all(|m| m.items.iter().all(|i| i.ty != t)) {
                        continue;
                    }
                    ui.colored_label(type_color(t), item_display_name(t));
                    for m in &maps {
                        let n = m.items.iter().filter(|i| i.ty == t).count();
                        ui.label(if n == 0 { String::new() } else { n.to_string() });
                    }
                    ui.end_row();
                }
            });

            if !sp.warnings.is_empty() {
                ui.add_space(12.0);
                ui.label(RichText::new("Notes").strong());
                for w in &sp.warnings {
                    ui.label(RichText::new(w).weak());
                }
            }
            if let Some((m, e)) = go {
                self.goto(sp, &m, &e);
            }
        });
    }

    fn matches_search(&self, s: &[&str]) -> bool {
        let q = self.search.trim().to_lowercase();
        q.is_empty() || s.iter().any(|x| x.to_lowercase().contains(&q))
    }

    fn map_view(&mut self, ui: &mut egui::Ui, md: &MapData, mr: &sim::MapResult) {
        egui::Panel::left(("list", md.name.as_str())).resizable(true).default_size(470.0).show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Search");
                ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("item, room or entity").desired_width(200.0));
                if ui.small_button("×").clicked() {
                    self.search.clear();
                }
            });
            self.layer_panel(ui, mr);
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                self.map_list(ui, mr)
            });
        });
        egui::CentralPanel::no_frame().show_inside(ui, |ui| self.map_plot(ui, md, mr));
    }

    /// One chip per kind of mark, with how many this map has, and All/None.
    fn layer_panel(&mut self, ui: &mut egui::Ui, mr: &sim::MapResult) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Show").strong());
            if ui.button("All").clicked() {
                self.show = Layers::all(true);
            }
            if ui.button("None").clicked() {
                self.show = Layers::all(false);
            }
            ui.label(RichText::new("Ctrl-click a chip to show only that").small().weak());
        });
        let mut solo: Option<Box<dyn FnOnce(&mut Layers)>> = None;
        let mut chip = |ui: &mut egui::Ui, on: &mut bool, col: Color32, name: &str, n: usize, set: Box<dyn FnOnce(&mut Layers)>| {
            if n == 0 {
                return; // nothing of this kind on this map: no chip
            }
            let col = if *on { col } else { Color32::from_gray(110) };
            let r = ui.toggle_value(on, RichText::new(format!("● {name} {n}")).color(col));
            if r.clicked() && ui.input(|i| i.modifiers.command) {
                solo = Some(set);
            }
        };
        let show = &mut self.show;
        let row = |ui: &mut egui::Ui, title: &str, any: bool, f: &mut dyn FnMut(&mut egui::Ui)| {
            if !any {
                return;
            }
            ui.horizontal_wrapped(|ui| {
                ui.add_sized([46.0, 18.0], egui::Label::new(RichText::new(title).small().weak()));
                f(ui);
            });
        };
        row(ui, "Items", !mr.items.is_empty(), &mut |ui| {
            for t in ITEM_ORDER {
                let n = mr.items.iter().filter(|i| i.ty == t).count();
                chip(ui, &mut show.items[t], type_color(t), item_display_name(t), n, Box::new(move |l| l.items[t] = true));
            }
        });
        row(ui, "Traps", !mr.traps.is_empty(), &mut |ui| {
            for k in 0..4 {
                let n = mr.traps.iter().filter(|t| t.kind.unwrap_or(3) == k).count();
                let name = sim::TRAP_TYPES.get(k).copied().unwrap_or("Unknown");
                chip(ui, &mut show.traps[k], TRAP_COLOR, name, n, Box::new(move |l| l.traps[k] = true));
            }
        });
        row(ui, "Props", !mr.props.is_empty(), &mut |ui| {
            for k in [sim::PROP_BRICK, 0, 2] {
                let n = mr.props.iter().filter(|p| p.kind == k).count();
                let col = if k == sim::PROP_BRICK { BRICK_COLOR } else { PROP_COLOR };
                chip(ui, &mut show.props[k], col, sim::PROP_TYPES[k], n, Box::new(move |l| l.props[k] = true));
            }
        });
        let n_feeds = mr.rats.iter().filter(|r| !r.hole && r.active).count();
        let n_corpses = mr.corpses.iter().filter(|c| !is_merged(mr, c)).count();
        row(ui, "Other", n_corpses > 0 || mr.locker.is_some() || n_feeds > 0, &mut |ui| {
            chip(ui, &mut show.corpses, CORPSE_COLOR, "Corpses", n_corpses, Box::new(|l| l.corpses = true));
            chip(ui, &mut show.locker, LOCKER_COLOR, "Locker", mr.locker.iter().count(), Box::new(|l| l.locker = true));
            chip(ui, &mut show.rat_feeds, RAT_FEED_COLOR, "Rat feeding spots", n_feeds, Box::new(|l| l.rat_feeds = true));
        });
        if let Some(set) = solo {
            *show = Layers::all(false);
            set(show);
        }
    }

    fn list_row(&mut self, ui: &mut egui::Ui, col: Color32, what: &str, room: &str, ent: &str, extra: &str) {
        let hl = self.highlight.as_deref() == Some(ent);
        ui.horizontal(|ui| {
            let (r, p) = ui.allocate_painter(Vec2::splat(12.0), Sense::hover());
            p.circle_filled(r.rect.center(), 5.0, col);
            let txt = RichText::new(what).color(col);
            let resp = ui.selectable_label(hl, if hl { txt.strong() } else { txt });
            ui.label(room);
            let tail = if extra.is_empty() { ent.to_string() } else { format!("{ent} — {extra}") };
            ui.label(RichText::new(tail).weak().small());
            if resp.clicked() {
                self.highlight = if hl { None } else { Some(ent.to_string()) };
            }
        });
    }

    fn map_list(&mut self, ui: &mut egui::Ui, mr: &sim::MapResult) {
        if let Some(l) = mr.locker.as_ref().filter(|_| self.show.locker) {
            ui.label(RichText::new("Locker").strong());
            let ent = format!("locker:{}", l.name);
            let code = l.code.map(|c| format!(" code {c:04}")).unwrap_or_default();
            self.list_row(ui, LOCKER_COLOR, &format!("{}'s locker", l.name), &l.room, &ent, &format!("{}{code}", l.area));
            ui.add_space(6.0);
        }

        ui.label(RichText::new(format!("Items ({})", mr.items.len())).strong());
        let order = |t: usize| [T_COMMSKEY, T_FUSE, T_POCKETBAG].iter().position(|&x| x == t).unwrap_or(9);
        let mut items = mr.items.clone();
        items.sort_by(|a, b| order(a.ty).cmp(&order(b.ty)).then(a.ty.cmp(&b.ty)).then(a.room.cmp(&b.room)));
        let mut last = usize::MAX;
        for it in &items {
            if !self.show.items[it.ty] || !self.matches_search(&[item_display_name(it.ty), &it.room, &it.entity]) {
                continue;
            }
            if it.ty != last {
                last = it.ty;
                let n = mr.items.iter().filter(|i| i.ty == it.ty).count();
                let slots = n + mr.empty_slots.iter().filter(|s| s.ty == it.ty).count();
                ui.add_space(3.0);
                ui.label(RichText::new(format!("{} — {n} of {slots} spots used", item_display_name(it.ty))).color(type_color(it.ty)).small());
            }
            self.list_row(ui, type_color(it.ty), item_display_name(it.ty), &it.room, &it.entity, &it.note);
        }

        let corpses: Vec<&sim::CorpseOut> = mr.corpses.iter().filter(|c| !is_merged(mr, c)).collect();
        if self.show.corpses && !corpses.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(format!("Corpses with dog tags ({})", corpses.len())).strong());
            for c in corpses {
                let code = c.code.as_ref().map(|(n, v)| format!("{n} code {v:04}")).unwrap_or_default();
                if !self.matches_search(&[&c.name, &c.room, &c.dogtag, &code, "dog tag"]) {
                    continue;
                }
                self.list_row(ui, CORPSE_COLOR, &format!("Dog tag: {}", c.dogtag), &c.room, &c.name, &code);
            }
        }
        let show = self.show;
        let traps: Vec<&sim::TrapOut> = mr.traps.iter().filter(|t| show.trap(t)).collect();
        if !traps.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(format!("Traps ({} of {})", traps.len(), mr.traps.len())).strong());
            if mr.name == "officer_hub" {
                ui.label(RichText::new("The Officer Hub's traps didn't match the saved games checked so far: treat them as a guess.").small().color(Color32::LIGHT_RED));
            }
            for t in traps {
                let k = t.kind.map(|k| sim::TRAP_TYPES[k]).unwrap_or("?");
                if !self.matches_search(&[k, "trap", &t.room, &t.entity]) {
                    continue;
                }
                self.list_row(ui, TRAP_COLOR, &format!("{k} trap"), &t.room, &t.entity, "");
            }
        }
        let n_props = mr.props.iter().filter(|p| self.show.props[p.kind]).count();
        if n_props > 0 {
            ui.add_space(8.0);
            ui.label(RichText::new(format!("Bricks and props ({n_props} of {})", mr.props.len())).strong());
            for ty in [sim::PROP_BRICK, 0, 2].into_iter().filter(|&ty| show.props[ty]) {
                let col = if ty == sim::PROP_BRICK { BRICK_COLOR } else { PROP_COLOR };
                let k = sim::PROP_TYPES[ty];
                for p in mr.props.iter().filter(|p| p.kind == ty) {
                    if !self.matches_search(&[k, &p.room, &p.entity]) {
                        continue;
                    }
                    self.list_row(ui, col, k, &p.room, &p.entity, if p.fixed { "always there" } else { "" });
                }
            }
        }
        let feeds: Vec<&sim::RatSpot> = mr.rats.iter().filter(|r| !r.hole && r.active).collect();
        if show.rat_feeds && !feeds.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(format!("Rat feeding spots ({})", feeds.len())).strong());
            ui.label(RichText::new("Corpses whose dog tag has no code are listed here, where the rats feed on them.").small().weak());
            for r in feeds {
                let corpse = r.corpse.as_deref().unwrap_or("");
                if let Some(c) = merged_corpse(mr, r) {
                    if !self.matches_search(&[&c.name, &c.room, &c.dogtag, "dog tag", "rat", "corpse"]) {
                        continue;
                    }
                    self.list_row(ui, RAT_FEED_COLOR, &format!("Rats + dog tag: {}", c.dogtag), &c.room, &c.name, "");
                } else {
                    if !self.matches_search(&[&r.area, &r.room, corpse, "rat"]) {
                        continue;
                    }
                    let what = if corpse.is_empty() { "Rats feed here".to_string() } else { format!("Rats at corpse {corpse}") };
                    self.list_row(ui, RAT_FEED_COLOR, &what, &r.room, &r.area, "");
                }
            }
        }
    }

    fn map_plot(&mut self, ui: &mut egui::Ui, md: &MapData, mr: &sim::MapResult) {
        // bounds of everything that can be placed, so the view doesn't jump between seeds
        let (mut x0, mut x1, mut z0, mut z1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for e in &md.entities {
            if matches!(e.kind, EntKind::Pickup | EntKind::Trap | EntKind::ExplosiveBarrel | EntKind::GasCanister | EntKind::HeavyThrowable) {
                x0 = x0.min(e.pos[0]);
                x1 = x1.max(e.pos[0]);
                z0 = z0.min(e.pos[2]);
                z1 = z1.max(e.pos[2]);
            }
        }
        for w in &md.walls {
            for p in [w.a, w.b] {
                x0 = x0.min(p[0]);
                x1 = x1.max(p[0]);
                z0 = z0.min(p[1]);
                z1 = z1.max(p[1]);
            }
        }
        if x0 > x1 {
            return;
        }
        if let Some(e) = &md.walls_error {
            ui.label(RichText::new(format!("The walls of this map couldn't be worked out ({e}), so only the marks are shown.")).small().color(Color32::from_rgb(230, 160, 80)));
        }
        ui.label(RichText::new("Top-down view. Scroll to zoom, drag to pan, double-click to reset. Hover a mark for details; click an entry on the left to highlight it.").small().weak());
        let avail = ui.available_size();
        let (resp, painter) = ui.allocate_painter(avail, Sense::click_and_drag());
        let rect = resp.rect;
        painter.rect_filled(rect, 4.0, Color32::from_gray(18));

        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let f = (scroll * 0.003).exp();
                let new_zoom = (self.zoom * f).clamp(0.3, 40.0);
                let f = new_zoom / self.zoom;
                if let Some(p) = resp.hover_pos() {
                    let c = rect.center() + self.pan;
                    self.pan += (p - c) * (1.0 - f);
                }
                self.zoom = new_zoom;
            }
        }
        if resp.dragged() {
            self.pan += resp.drag_delta();
        }
        if resp.double_clicked() {
            self.zoom = 1.0;
            self.pan = Vec2::ZERO;
        }

        let pad = 20.0;
        let w = (x1 - x0).max(1.0);
        let h = (z1 - z0).max(1.0);
        let base = ((rect.width() - 2.0 * pad) / w).min((rect.height() - 2.0 * pad) / h);
        let scale = base * self.zoom;
        let cx = (x0 + x1) / 2.0;
        let cz = (z0 + z1) / 2.0;
        let center = rect.center() + self.pan;
        let to_screen = |p: [f32; 3]| Pos2::new(center.x + (p[0] - cx) * scale, center.y + (p[2] - cz) * scale);
        let painter = painter.with_clip_rect(rect);
        painter.add(wall_mesh(&md.walls, rect, ui.ctx().pixels_per_point(), |p| Pos2::new(center.x + (p[0] - cx) * scale, center.y + (p[1] - cz) * scale)));

        // room names once zoomed in
        if self.zoom > 1.5 {
            for a in &md.areas {
                if a.name.starts_with("VisibilityArea_") {
                    painter.text(to_screen(a.pos), egui::Align2::CENTER_CENTER, pretty_room(&a.name), egui::FontId::proportional(11.0), Color32::from_gray(75));
                }
            }
        }

        let mut hover: Vec<(Pos2, String)> = vec![];
        let hl = self.highlight.clone();
        let mut hl_pos = None;
        let mut mark = |pos: [f32; 3], ent: &str, label: String, draw: &dyn Fn(&egui::Painter, Pos2)| {
            let p = to_screen(pos);
            draw(&painter, p);
            if hl.as_deref() == Some(ent) {
                hl_pos = Some(p);
            }
            hover.push((p, label));
        };

        for r in mr.rats.iter().filter(|r| !r.hole && r.active && self.show.rat_feeds) {
            let merged = merged_corpse(mr, r);
            let (pos, ent, label) = match merged {
                Some(c) => (c.pos.unwrap_or(r.pos), c.name.as_str(), format!("Corpse {}, rats feed here\ndog tag: {}\n{}", c.name, c.dogtag, c.room)),
                None => {
                    let corpse = r.corpse.as_ref().map(|c| format!("\ncorpse {c}")).unwrap_or_default();
                    (r.pos, r.area.as_str(), format!("Rat feeding spot{corpse}\n{}\n{}", r.room, r.area))
                }
            };
            let ring = merged.is_some();
            mark(pos, ent, label, &move |pt, p| {
                pt.circle_filled(p, 7.0, RAT_FEED_COLOR.gamma_multiply(0.35));
                pt.circle_filled(p, 4.0, RAT_FEED_COLOR);
                if ring {
                    pt.circle_stroke(p, 6.0, Stroke::new(1.5, CORPSE_COLOR));
                }
            });
        }
        {
            for pr in mr.props.iter().filter(|p| self.show.props[p.kind]) {
                let fixed = if pr.fixed { " (always there)" } else { "" };
                let label = format!("{}{fixed}\n{}\n{}", sim::PROP_TYPES[pr.kind], pr.room, pr.entity);
                let col = if pr.kind == sim::PROP_BRICK { BRICK_COLOR } else { PROP_COLOR };
                mark(pr.pos, &pr.entity, label, &move |pt, p| {
                    pt.rect_filled(egui::Rect::from_center_size(p, Vec2::splat(6.0)), 1.0, col);
                });
            }
        }
        {
            for t in mr.traps.iter().filter(|t| self.show.trap(t)) {
                let label = format!("{} trap\n{}\n{}", t.kind.map(|k| sim::TRAP_TYPES[k]).unwrap_or("?"), t.room, t.entity);
                mark(t.pos, &t.entity, label, &|pt, p| {
                    let pts = vec![p + Vec2::new(0.0, -5.0), p + Vec2::new(4.5, 4.0), p + Vec2::new(-4.5, 4.0)];
                    pt.add(egui::Shape::convex_polygon(pts, TRAP_COLOR, Stroke::NONE));
                });
            }
        }
        if self.show.corpses {
            for c in mr.corpses.iter().filter(|c| !is_merged(mr, c)) {
                let Some(pos) = c.pos else { continue };
                let code = c.code.as_ref().map(|(n, v)| format!("\n{n} code {v:04}")).unwrap_or_default();
                mark(pos, &c.name, format!("Corpse {}\ndog tag: {}{code}\n{}", c.name, c.dogtag, c.room), &|pt, p| {
                    pt.circle_stroke(p, 5.0, Stroke::new(2.0, CORPSE_COLOR));
                });
            }
        }
        for it in &mr.items {
            if !self.show.items[it.ty] {
                continue;
            }
            let key = matches!(it.ty, T_COMMSKEY | T_FUSE | T_POCKETBAG);
            let col = type_color(it.ty);
            let note = if it.note.is_empty() { String::new() } else { format!("\n{}", it.note) };
            let label = format!("{}\n{}\n{}{note}", item_display_name(it.ty), it.room, it.entity);
            mark(it.pos, &it.entity, label, &move |pt, p| {
                if key {
                    pt.circle_filled(p, 6.0, col);
                    pt.circle_stroke(p, 6.0, Stroke::new(1.5, Color32::BLACK));
                } else {
                    pt.circle_filled(p, 3.5, col);
                }
            });
        }
        if let Some(l) = mr.locker.as_ref().filter(|_| self.show.locker) {
            if let Some(pos) = l.pos {
                let ent = format!("locker:{}", l.name);
                mark(pos, &ent, format!("{}'s locker\n{}\n{}", l.name, l.room, l.area), &|pt, p| {
                    pt.rect_stroke(egui::Rect::from_center_size(p, Vec2::splat(12.0)), 2.0, Stroke::new(2.0, LOCKER_COLOR), egui::StrokeKind::Middle);
                });
            }
        }
        if let Some(p) = hl_pos {
            let t = ui.input(|i| i.time) as f32;
            let r = 12.0 + 4.0 * (t * 4.0).sin();
            painter.circle_stroke(p, r, Stroke::new(2.5, Color32::WHITE));
            ui.ctx().request_repaint();
        }

        // legend
        let mut y = rect.top() + 8.0;
        let legend: Vec<(&str, Color32)> = {
            // only what is shown and present on this map
            let mut v = vec![];
            for t in ITEM_ORDER.into_iter().filter(|&t| self.show.items[t] && mr.items.iter().any(|i| i.ty == t)) {
                v.push((item_display_name(t), type_color(t)));
            }
            if mr.traps.iter().any(|t| self.show.trap(t)) {
                v.push(("Trap", TRAP_COLOR));
            }
            if mr.props.iter().any(|p| p.kind != sim::PROP_BRICK && self.show.props[p.kind]) {
                v.push(("Prop", PROP_COLOR));
            }
            if self.show.props[sim::PROP_BRICK] && mr.props.iter().any(|p| p.kind == sim::PROP_BRICK) {
                v.push(("Brick", BRICK_COLOR));
            }
            if self.show.corpses && mr.corpses.iter().any(|c| c.pos.is_some() && !is_merged(mr, c)) {
                v.push(("Corpse", CORPSE_COLOR));
            }
            if self.show.locker && mr.locker.as_ref().is_some_and(|l| l.pos.is_some()) {
                v.push(("Locker", LOCKER_COLOR));
            }
            if self.show.rat_feeds && mr.rats.iter().any(|r| !r.hole && r.active) {
                v.push(("Rats feed", RAT_FEED_COLOR));
            }
            v
        };
        for &(txt, col) in &legend {
            painter.circle_filled(Pos2::new(rect.right() - 130.0, y + 7.0), 4.0, col);
            painter.text(Pos2::new(rect.right() - 120.0, y), egui::Align2::LEFT_TOP, txt, egui::FontId::proportional(12.0), Color32::from_gray(200));
            y += 16.0;
        }

        if let Some(mp) = resp.hover_pos() {
            let best = hover.iter().map(|(p, _)| p.distance(mp)).fold(f32::MAX, f32::min);
            if best < 8.0 {
                let near: Vec<String> = hover.iter().filter(|(p, _)| p.distance(mp) < best + 2.0).map(|(_, l)| l.clone()).collect();
                resp.on_hover_ui_at_pointer(|ui| {
                    for (i, l) in near.iter().enumerate() {
                        if i > 0 {
                            ui.separator();
                        }
                        ui.label(l.as_str());
                    }
                });
            }
        }
    }
}

/// The corpse a feeding spot belongs to, when that corpse's dog tag carries no code: then the two
/// are shown as one mark, under the rat feeding spots.
fn merged_corpse<'a>(mr: &'a sim::MapResult, r: &sim::RatSpot) -> Option<&'a sim::CorpseOut> {
    let name = r.corpse.as_deref()?;
    mr.corpses.iter().find(|c| c.name == name && c.code.is_none())
}

/// Whether a corpse is shown with its feeding spot instead of on its own.
fn is_merged(mr: &sim::MapResult, c: &sim::CorpseOut) -> bool {
    c.code.is_none() && mr.rats.iter().any(|r| !r.hole && r.active && r.corpse.as_deref() == Some(c.name.as_str()))
}

/// The walls as one mesh of thin anti-aliased lines (tens of thousands of them: much cheaper than
/// a shape each). Lines outside `clip` are left out.
fn wall_mesh(walls: &[crate::walls::WallSeg], clip: egui::Rect, ppp: f32, to_screen: impl Fn([f32; 2]) -> Pos2) -> egui::Shape {
    let mut mesh = egui::Mesh::default();
    let core = WALL_COLOR;
    let clear = Color32::TRANSPARENT;
    let half = 0.5; // half the solid width, points
    let feather = 1.0 / ppp; // one physical pixel
    for w in walls {
        let (a, b) = (to_screen(w.a), to_screen(w.b));
        if a.x.max(b.x) < clip.left() || a.x.min(b.x) > clip.right() || a.y.max(b.y) < clip.top() || a.y.min(b.y) > clip.bottom() {
            continue;
        }
        let d = b - a;
        let len = d.length();
        // a sliver still gets a dot
        let (dir, a, b) = if len < 0.5 { (Vec2::X, a - Vec2::X * 0.25, b + Vec2::X * 0.25) } else { (d / len, a, b) };
        let n = dir.rot90();
        let i = mesh.vertices.len() as u32;
        for p in [a, b] {
            mesh.colored_vertex(p - n * (half + feather), clear);
            mesh.colored_vertex(p - n * half, core);
            mesh.colored_vertex(p + n * half, core);
            mesh.colored_vertex(p + n * (half + feather), clear);
        }
        for k in 0..3 {
            mesh.add_triangle(i + k, i + k + 1, i + 4 + k);
            mesh.add_triangle(i + k + 1, i + 5 + k, i + 4 + k);
        }
    }
    egui::Shape::mesh(mesh)
}
