use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use egui::{
    text::LayoutJob, Color32, FontId, Frame, Margin, Pos2, RichText, Stroke,
    TextFormat, Ui, Vec2,
};

use crate::codegen;
use crate::http;
use crate::model::{
    Auth, BodyKind, Environment, HistoryEntry, KeyValue, Method, RequestSpec, ResponseData,
};
use crate::store::{self, AppState};

// ── Ardia-inspired — dark navy sidebar, near-black content, vivid orange accent
// Content area: very dark, almost black, with just a hint of cool blue
const BG:          Color32 = Color32::from_rgb(10,  10,  14);   // main content bg
const SURF:        Color32 = Color32::from_rgb(26,  28,  42);   // elevated card / popover
const SURF_LOW:    Color32 = Color32::from_rgb(18,  20,  32);   // sidebar — clearly navy vs BG
const SURF_MID:    Color32 = Color32::from_rgb(10,  10,  14);   // = BG alias
const SURF_HIGH:   Color32 = Color32::from_rgb(30,  34,  52);   // active tab bg
const SURF_HIGHEST:Color32 = Color32::from_rgb(44,  48,  70);   // hover / focus ring

// Control fills — noticeably blue-tinted
const FILL:        Color32 = Color32::from_rgb(38,  40,  60);   // text-field bg
const FILL2:       Color32 = Color32::from_rgb(28,  30,  46);   // secondary fill

// Accent — Rustman orange, vivid against the dark navy
const PRIMARY:        Color32 = Color32::from_rgb(255, 149,   0);
const PRIMARY_CONT:   Color32 = Color32::from_rgb(72,  38,   0);
const ON_PRIM_CONT:   Color32 = Color32::from_rgb(255, 200, 130);
const SECONDARY:      Color32 = Color32::from_rgb(140, 148, 180);  // blue-grey
const SEC_CONT:       Color32 = Color32::from_rgb(28,  30,  48);

// Text — cool white, reads clearly on navy
const ON_SURF:     Color32 = Color32::from_rgb(228, 230, 240);   // primary text
const ON_SURF_VAR: Color32 = Color32::from_rgb(120, 128, 160);   // secondary text
const OUTLINE:     Color32 = Color32::from_rgb(40,  44,  66);    // separator — visible but subtle
const OUTLINE_VAR: Color32 = Color32::from_rgb(22,  24,  38);    // ghost separator

// Semantic
const ERROR:   Color32 = Color32::from_rgb(255,  80,  70);
const SUCCESS: Color32 = Color32::from_rgb( 60, 220, 100);
const WARNING: Color32 = Color32::from_rgb(255, 214,  10);

// Aliases
const ORANGE:      Color32 = PRIMARY;
const BLUE_SEND:   Color32 = Color32::from_rgb( 60, 150, 255);
const SIDEBAR_BG:  Color32 = SURF_LOW;
const PANEL_BG:    Color32 = SURF_MID;
const TABBAR_BG:   Color32 = SURF_LOW;
const INPUT_BG:    Color32 = FILL;
const ROW_STRIPE:  Color32 = Color32::from_rgb(16, 18, 28);
const BORDER:      Color32 = OUTLINE;
const TEXT_DIM:    Color32 = Color32::from_rgb(70,  76, 106);
const TEXT_MID:    Color32 = ON_SURF_VAR;
const TEXT_BRIGHT: Color32 = ON_SURF;

// JSON syntax
const JSON_KEY:   Color32 = Color32::from_rgb(255, 159,  10);  // orange
const JSON_STR:   Color32 = Color32::from_rgb( 48, 209,  88);  // green
const JSON_NUM:   Color32 = Color32::from_rgb( 10, 132, 255);  // blue
const JSON_BOOL:  Color32 = Color32::from_rgb(191,  90, 242);  // purple
const JSON_PUNCT: Color32 = Color32::from_rgb(174, 174, 178);  // secondaryLabel
const JSON_LNUM:  Color32 = Color32::from_rgb( 72,  72,  74);  // quaternaryLabel

// macOS 27 corner radii
const SHAPE_FULL:    u8 = 20;  // capsule buttons, pills
const SHAPE_LARGE:   u8 = 12;  // cards, popovers
const SHAPE_MEDIUM:  u8 = 8;   // controls, text fields
const SHAPE_SMALL:   u8 = 6;   // chips, badges
const SHAPE_XS:      u8 = 4;   // row highlights

fn method_color(m: &Method) -> Color32 {
    match m {
        Method::Get     => Color32::from_rgb( 48, 209,  88),  // systemGreen
        Method::Post    => Color32::from_rgb(255, 159,  10),  // systemOrange
        Method::Put     => Color32::from_rgb( 10, 132, 255),  // systemBlue
        Method::Patch   => Color32::from_rgb(191,  90, 242),  // systemPurple
        Method::Delete  => Color32::from_rgb(255,  69,  58),  // systemRed
        Method::Head | Method::Options => Color32::from_rgb(99, 99, 102),
    }
}

fn method_bg(m: &Method) -> Color32 {
    // Tinted background behind the method chip
    method_color(m).gamma_multiply(0.15)
}

fn status_color(status: u16) -> Color32 {
    match status {
        200..=299 => SUCCESS,
        300..=399 => WARNING,
        400..=499 => ERROR,
        500..=599 => Color32::from_rgb(220, 50, 50),
        _ => ON_SURF_VAR,
    }
}

// ── Tabs ─────────────────────────────────────────────────────────────────────
#[derive(PartialEq, Clone)]
enum RequestTab { Params, Headers, Body, Auth }

#[derive(PartialEq)]
enum ResponseTab { Body, Raw, Headers }

#[derive(PartialEq)]
enum CodegenLang { Curl, Python, JavaScript }

#[derive(PartialEq)]
enum ImportKind { Curl, PostmanCollection }

#[derive(PartialEq)]
enum SidebarTab { Collections, History }

#[derive(PartialEq)]
enum AuthKind { None, Bearer, Basic, ApiKeyHeader, ApiKeyQuery }

// A "browser-style" open tab
#[derive(Clone)]
struct OpenTab {
    request: RequestSpec,
    dirty: bool,
}

// ── App ───────────────────────────────────────────────────────────────────────
pub struct RustmanApp {
    // Open tabs (Postman-style multi-tab)
    tabs: Vec<OpenTab>,
    active_tab: usize,

    request_tab: RequestTab,
    response_tab: ResponseTab,
    sidebar_tab: SidebarTab,

    response: Option<ResponseData>,
    error: Option<String>,
    loading: bool,

    tx: Sender<Result<ResponseData, String>>,
    rx: Receiver<Result<ResponseData, String>>,

    state: AppState,

    // Sidebar search
    sidebar_search: String,

    // Environment editor
    env_editor_open: bool,
    new_env_name: String,
    env_var_buf: (String, String),

    // Collections / save
    new_collection_name: String,
    save_to_collection: Option<usize>,
    new_request_name: String,

    // Auth UI
    auth_kind: AuthKind,
    bearer_token: String,
    basic_user: String,
    basic_pass: String,
    apikey_key: String,
    apikey_val: String,

    // Code generation window
    codegen_open: bool,
    codegen_lang: CodegenLang,
    codegen_output: String,

    // Import window
    import_open: bool,
    import_text: String,
    import_error: Option<String>,
    import_kind: ImportKind,

    // Update checker
    update_available: Option<String>,  // Some("v0.2.0") when a newer version exists
    update_rx: Option<Receiver<String>>,
}

impl RustmanApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let state = store::load();
        let (tx, rx) = mpsc::channel();

        // ── macOS 27 visuals — no borders, system fills ───────────────────
        let mut v = egui::Visuals::dark();
        v.panel_fill         = BG;
        v.window_fill        = SURF;
        v.faint_bg_color     = SURF_LOW;
        v.extreme_bg_color   = FILL;
        v.window_stroke      = Stroke::NONE;
        v.popup_shadow       = egui::Shadow::NONE;
        // macOS controls: neutral gray fills, no strokes
        v.widgets.noninteractive.bg_fill   = Color32::TRANSPARENT;
        v.widgets.noninteractive.bg_stroke = Stroke::NONE;
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, ON_SURF_VAR);
        v.widgets.inactive.bg_fill         = FILL2;
        v.widgets.inactive.bg_stroke       = Stroke::NONE;
        v.widgets.inactive.fg_stroke       = Stroke::new(1.0_f32, ON_SURF);
        v.widgets.hovered.bg_fill          = SURF_HIGHEST;
        v.widgets.hovered.bg_stroke        = Stroke::NONE;
        v.widgets.hovered.fg_stroke        = Stroke::new(1.0_f32, ON_SURF);
        v.widgets.active.bg_fill           = FILL;
        v.widgets.active.bg_stroke         = Stroke::NONE;
        v.widgets.active.fg_stroke         = Stroke::new(1.0_f32, ON_SURF);
        v.selection.bg_fill  = BLUE_SEND.gamma_multiply(0.3);
        v.selection.stroke   = Stroke::NONE;
        v.hyperlink_color    = BLUE_SEND;
        v.selection.bg_fill  = BLUE_SEND.gamma_multiply(0.3);
        v.selection.stroke   = Stroke::NONE;
        v.hyperlink_color    = BLUE_SEND;
        cc.egui_ctx.set_visuals(v);

        // ── M3 type scale + spacing ───────────────────────────────────────
        let mut s = (*cc.egui_ctx.style()).clone();
        // M3 type scale: Display/Headline/Title/Body/Label
        s.text_styles.insert(egui::TextStyle::Body,     FontId::proportional(14.0)); // Body Large
        s.text_styles.insert(egui::TextStyle::Small,    FontId::proportional(12.0)); // Label Medium
        s.text_styles.insert(egui::TextStyle::Button,   FontId::proportional(14.0)); // Label Large
        s.text_styles.insert(egui::TextStyle::Heading,  FontId::proportional(16.0)); // Title Medium
        s.text_styles.insert(egui::TextStyle::Monospace,FontId::monospace(13.0));
        // M3 spacing: 4dp grid
        s.spacing.item_spacing   = Vec2::new(8.0, 6.0);
        s.spacing.button_padding = Vec2::new(16.0, 8.0); // M3 button internal padding
        s.spacing.window_margin  = Margin::same(16);
        s.spacing.scroll = egui::style::ScrollStyle::solid();
        cc.egui_ctx.set_style(s);

        let mut app = Self {
            tabs: vec![OpenTab { request: RequestSpec::default(), dirty: false }],
            active_tab: 0,
            request_tab: RequestTab::Params,
            response_tab: ResponseTab::Body,
            sidebar_tab: SidebarTab::Collections,
            response: None,
            error: None,
            loading: false,
            tx,
            rx,
            state,
            sidebar_search: String::new(),
            env_editor_open: false,
            new_env_name: String::new(),
            env_var_buf: (String::new(), String::new()),
            new_collection_name: String::new(),
            save_to_collection: None,
            new_request_name: String::new(),
            auth_kind: AuthKind::None,
            bearer_token: String::new(),
            basic_user: String::new(),
            basic_pass: String::new(),
            apikey_key: String::new(),
            apikey_val: String::new(),
            codegen_open: false,
            codegen_lang: CodegenLang::Curl,
            codegen_output: String::new(),
            import_open: false,
            import_text: String::new(),
            import_error: None,
            import_kind: ImportKind::Curl,
            update_available: None,
            update_rx: None,
        };

        if app.state.environments.is_empty() {
            app.state.environments.push(Environment {
                name: "No Environment".into(),
                vars: Default::default(),
            });
        }

        // ── Background update check ───────────────────────────────────────
        let (utx, urx) = mpsc::channel::<String>();
        app.update_rx = Some(urx);
        thread::spawn(move || {
            const CURRENT: &str = env!("CARGO_PKG_VERSION");
            let url = "https://api.github.com/repos/jithintm/rustman/releases/latest";
            let Ok(resp) = reqwest::blocking::Client::builder()
                .user_agent("rustman-updater")
                .timeout(std::time::Duration::from_secs(8))
                .build()
                .and_then(|c| c.get(url).send())
            else { return; };
            let Ok(json) = resp.json::<serde_json::Value>() else { return; };
            let Some(tag) = json["tag_name"].as_str() else { return; };
            let latest = tag.trim_start_matches('v');
            if latest != CURRENT {
                let _ = utx.send(tag.to_string());
            }
        });

        app
    }

    fn cur_request(&self) -> &RequestSpec { &self.tabs[self.active_tab].request }
    fn cur_request_mut(&mut self) -> &mut RequestSpec { &mut self.tabs[self.active_tab].request }

    fn active_env(&self) -> &Environment {
        self.state.environments.get(self.state.active_env).unwrap()
    }

    fn open_new_tab(&mut self, req: RequestSpec) {
        // Check if already open
        if let Some(i) = self.tabs.iter().position(|t| t.request.name == req.name && t.request.url == req.url) {
            self.active_tab = i;
        } else {
            self.tabs.push(OpenTab { request: req, dirty: false });
            self.active_tab = self.tabs.len() - 1;
        }
        self.sync_auth_ui();
        self.response = None;
        self.error = None;
    }

    fn sync_auth_ui(&mut self) {
        match &self.tabs[self.active_tab].request.auth {
            Auth::None => self.auth_kind = AuthKind::None,
            Auth::Bearer(t) => { self.auth_kind = AuthKind::Bearer; self.bearer_token = t.clone(); }
            Auth::Basic { username, password } => {
                self.auth_kind = AuthKind::Basic;
                self.basic_user = username.clone();
                self.basic_pass = password.clone();
            }
            Auth::ApiKey { key, value, in_header } => {
                self.auth_kind = if *in_header { AuthKind::ApiKeyHeader } else { AuthKind::ApiKeyQuery };
                self.apikey_key = key.clone();
                self.apikey_val = value.clone();
            }
        }
    }

    fn send_request(&mut self, ctx: egui::Context) {
        // Build auth first (avoid simultaneous borrows)
        let auth = match self.auth_kind {
            AuthKind::None => Auth::None,
            AuthKind::Bearer => Auth::Bearer(self.bearer_token.clone()),
            AuthKind::Basic => Auth::Basic { username: self.basic_user.clone(), password: self.basic_pass.clone() },
            AuthKind::ApiKeyHeader => Auth::ApiKey { key: self.apikey_key.clone(), value: self.apikey_val.clone(), in_header: true },
            AuthKind::ApiKeyQuery => Auth::ApiKey { key: self.apikey_key.clone(), value: self.apikey_val.clone(), in_header: false },
        };
        self.cur_request_mut().auth = auth;
        self.loading = true;
        self.response = None;
        self.error = None;
        let spec = self.cur_request().clone();
        let env = self.active_env().clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(http::execute(&spec, &env));
            ctx.request_repaint();
        });
    }

    // ── Vertical tab list (Ardia-style: lives in the sidebar) ───────────────
    fn draw_sidebar_tabs(&mut self, ui: &mut Ui) {
        let mut close_tab: Option<usize> = None;

        // Collect display data first to avoid simultaneous borrows
        let tab_data: Vec<(String, Color32, bool)> = self.tabs.iter().enumerate().map(|(i, tab)| {
            let active = i == self.active_tab;
            let mc = method_color(&tab.request.method);
            let name = if tab.request.name.is_empty() || tab.request.name == "New Request" {
                if tab.request.url.is_empty() { "New Request".into() }
                else { truncate(&tab.request.url, 24).to_string() }
            } else {
                truncate(&tab.request.name, 24).to_string()
            };
            (name, mc, tab.dirty)
        }).collect();

        for (i, (tab_name, mc, dirty)) in tab_data.into_iter().enumerate() {
            let active = i == self.active_tab;
            let mut clicked = false;
            let mut close_this = false;

            ui.push_id(i, |ui| {
                let fill = if active { SURF_HIGH } else { Color32::TRANSPARENT };
                let resp = Frame::none()
                    .fill(fill)
                    .rounding(SHAPE_MEDIUM)
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let cursor = ui.cursor().left_top() + Vec2::new(0.0, 9.0);
                            ui.painter().circle_filled(cursor, 4.0, mc);
                            ui.add_space(10.0);
                            ui.colored_label(
                                if active { ON_SURF } else { ON_SURF_VAR },
                                RichText::new(&tab_name).size(12.5),
                            );
                            if dirty {
                                ui.colored_label(PRIMARY.gamma_multiply(0.7), " •");
                            }
                            if active || ui.rect_contains_pointer(ui.max_rect()) {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.add(egui::Label::new(
                                        RichText::new("×").color(TEXT_DIM).size(13.0)
                                    ).sense(egui::Sense::click())).clicked() {
                                        close_this = true;
                                    }
                                });
                            }
                        });
                    });

                if ui.interact(resp.response.rect, ui.id().with("tab_click"), egui::Sense::click()).clicked() {
                    clicked = true;
                }
            });

            if clicked {
                self.active_tab = i;
                self.sync_auth_ui();
                self.response = None;
                self.error = None;
            }
            if close_this { close_tab = Some(i); }
        }

        // New tab row
        ui.add_space(2.0);
        if ui.add(
            egui::Button::new(RichText::new("+ New Request").color(TEXT_DIM).size(12.0))
                .fill(Color32::TRANSPARENT)
                .frame(false),
        ).clicked() {
            self.tabs.push(OpenTab { request: RequestSpec::default(), dirty: false });
            self.active_tab = self.tabs.len() - 1;
            self.auth_kind = AuthKind::None;
            self.response = None;
            self.error = None;
        }

        if let Some(i) = close_tab {
            if self.tabs.len() > 1 {
                self.tabs.remove(i);
                self.active_tab = self.active_tab.min(self.tabs.len() - 1);
                self.sync_auth_ui();
                self.response = None;
                self.error = None;
            }
        }
    }

    // ── Left sidebar — Ardia-style: brand + tabs at top, then collections ───
    fn draw_sidebar(&mut self, ui: &mut Ui) {
        // Brand
        ui.horizontal(|ui| {
            ui.label(RichText::new("Rustman").color(ON_SURF).strong().size(14.0));
            ui.colored_label(PRIMARY, "·");
        });
        ui.add_space(10.0);

        // Vertical tabs (Ardia-style)
        self.draw_sidebar_tabs(ui);

        ui.add_space(16.0);

        // Search bar — pill
        Frame::none()
            .fill(SURF_HIGH)
            .rounding(SHAPE_FULL)
            .inner_margin(Margin::symmetric(12, 5))
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.sidebar_search)
                        .hint_text("Search")
                        .frame(false)
                        .text_color(ON_SURF)
                        .desired_width(f32::INFINITY),
                );
            });

        ui.add_space(8.0);

        // History / Collections toggle
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            m3_sidebar_tab(ui, &mut self.sidebar_tab, SidebarTab::History, "History");
            m3_sidebar_tab(ui, &mut self.sidebar_tab, SidebarTab::Collections, "Collections");
        });
        ui.add_space(8.0);

        match self.sidebar_tab {
            SidebarTab::History => self.draw_history(ui),
            SidebarTab::Collections => self.draw_collections(ui),
        }

        // Env toolbar at the bottom of the sidebar
        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            ui.add_space(4.0);
            // thin divider
            let r = ui.available_rect_before_wrap();
            ui.painter().line_segment(
                [Pos2::new(r.left(), r.top()), Pos2::new(r.right(), r.top())],
                Stroke::new(1.0_f32, OUTLINE),
            );
            ui.add_space(6.0);
            self.draw_env_toolbar(ui);
        });
    }

    fn draw_history(&mut self, ui: &mut Ui) {
        let filter = self.sidebar_search.to_lowercase();
        let mut load: Option<RequestSpec> = None;
        let mut clear = false;

        for (i, entry) in self.state.history.iter().enumerate().rev().take(100) {
            if !filter.is_empty() && !entry.request.url.to_lowercase().contains(&filter) {
                continue;
            }
            ui.push_id(i, |ui| {
                // M3 nav drawer item — pill highlight on hover
                let available = ui.available_rect_before_wrap();
                let hovered = ui.rect_contains_pointer(available);
                let item_rect = egui::Rect::from_min_size(
                    available.left_top(),
                    Vec2::new(available.width(), 36.0),
                );
                if hovered {
                    ui.painter().rect_filled(item_rect, SHAPE_FULL, SURF_HIGHEST);
                }
                ui.horizontal(|ui| {
                    ui.set_height(36.0);
                    ui.add_space(12.0);
                    // Method colored dot
                    let mc = method_color(&entry.request.method);
                    Frame::none()
                        .fill(mc.gamma_multiply(0.18))
                        .rounding(SHAPE_XS)
                        .inner_margin(Margin::symmetric(4, 2))
                        .show(ui, |ui| {
                            ui.colored_label(mc,
                                RichText::new(entry.request.method.as_str()).size(10.0).strong());
                        });
                    ui.add_space(6.0);
                    if ui.add(egui::Label::new(
                        RichText::new(truncate(&entry.request.url, 18)).color(ON_SURF_VAR).size(12.5)
                    ).sense(egui::Sense::click())).clicked() {
                        load = Some(entry.request.clone());
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(8.0);
                        ui.colored_label(status_color(entry.status),
                            RichText::new(entry.status.to_string()).size(11.0));
                    });
                });
            });
        }

        if !self.state.history.is_empty() {
            ui.add_space(8.0);
            if ui.add(
                egui::Button::new(RichText::new("Clear history").color(ERROR).size(12.5))
                    .fill(Color32::TRANSPARENT)
                    .frame(false)
            ).clicked() {
                clear = true;
            }
        }

        if let Some(req) = load { self.open_new_tab(req); }
        if clear { self.state.history.clear(); store::save(&self.state); }
    }

    fn draw_collections(&mut self, ui: &mut Ui) {
        // New collection — inline text field + subtle confirm
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.new_collection_name)
                .hint_text("+ New Collection")
                .frame(false)
                .text_color(ON_SURF_VAR)
                .desired_width(f32::INFINITY));
            if !self.new_collection_name.is_empty() {
                if ui.add(egui::Button::new(RichText::new("↵").color(PRIMARY).size(13.0))
                    .fill(Color32::TRANSPARENT).frame(false)).clicked()
                {
                    self.state.collections.push(crate::model::Collection {
                        name: self.new_collection_name.drain(..).collect(),
                        requests: vec![],
                    });
                    store::save(&self.state);
                }
            }
        });

        ui.add_space(4.0);
        let filter = self.sidebar_search.to_lowercase();

        let mut load: Option<RequestSpec> = None;
        let mut del_col: Option<usize> = None;
        let mut export_col: Option<usize> = None;
        let mut del_req: Option<(usize, usize)> = None;

        for (ci, col) in self.state.collections.iter().enumerate() {
            ui.collapsing(
                RichText::new(&col.name).color(TEXT_BRIGHT).size(13.0).strong(),
                |ui| {
                    for (ri, req) in col.requests.iter().enumerate() {
                        if !filter.is_empty() && !req.name.to_lowercase().contains(&filter)
                            && !req.url.to_lowercase().contains(&filter) { continue; }

                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            ui.colored_label(method_color(&req.method),
                                RichText::new(req.method.as_str()).size(10.5).strong());
                            if ui.add(egui::Label::new(
                                RichText::new(if req.name.is_empty() { &req.url } else { &req.name })
                                    .color(TEXT_MID).size(12.0)
                            ).sense(egui::Sense::click())).clicked() {
                                load = Some(req.clone());
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button(RichText::new("✕").color(TEXT_DIM)).clicked() {
                                    del_req = Some((ci, ri));
                                }
                            });
                        });
                    }
                },
            );
            ui.horizontal(|ui| {
                ui.add_space(4.0);
                if ui.small_button(RichText::new("🗑").color(TEXT_DIM)).on_hover_text("Delete collection").clicked() {
                    del_col = Some(ci);
                }
                if ui.small_button(RichText::new("↓ Export").color(TEXT_DIM)).on_hover_text("Export as Postman JSON").clicked() {
                    export_col = Some(ci);
                }
            });
        }

        if let Some((ci, ri)) = del_req { self.state.collections[ci].requests.remove(ri); store::save(&self.state); }
        if let Some(ci) = del_col { self.state.collections.remove(ci); store::save(&self.state); }
        if let Some(ci) = export_col {
            if let Some(col) = self.state.collections.get(ci) {
                let json = codegen::export_collection_postman(col);
                // Write to ~/Downloads/<name>.postman_collection.json
                let filename = format!("{}.postman_collection.json",
                    col.name.replace(' ', "_").replace('/', "_"));
                let path = std::path::Path::new(&std::env::var("HOME").unwrap_or(".".into()))
                    .join("Downloads").join(&filename);
                if std::fs::write(&path, &json).is_ok() {
                    eprintln!("Exported to {}", path.display());
                }
            }
        }
        if let Some(req) = load { self.open_new_tab(req); }
    }

    // ── Request builder ───────────────────────────────────────────────────────
    fn draw_request_panel(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        // Request name
        {
            let req = self.cur_request_mut();
            ui.add(egui::TextEdit::singleline(&mut req.name)
                .hint_text("Request name")
                .text_color(TEXT_BRIGHT)
                .font(FontId::proportional(15.0))
                .frame(false)
                .desired_width(f32::INFINITY));
        }

        ui.add_space(4.0);

        // URL bar — method left, Send anchored right, URL fills middle
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;

            // Method — colored text ComboBox, fixed width
            let mc = method_color(&self.cur_request().method);
            egui::ComboBox::from_id_salt("method_cb")
                .selected_text(RichText::new(self.cur_request().method.as_str()).color(mc).strong().size(14.0))
                .width(70.0)
                .show_ui(ui, |ui| {
                    for m in Method::all() {
                        let c = method_color(m);
                        let cur = self.cur_request().method.clone();
                        if ui.selectable_label(cur == *m,
                            RichText::new(m.as_str()).color(c).strong()).clicked()
                        {
                            self.cur_request_mut().method = m.clone();
                            self.tabs[self.active_tab].dirty = true;
                        }
                    }
                });

            // Right-to-left: Send anchors right, URL field fills remaining space
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Send — pill button (rendered first = rightmost)
                let send_lbl = if self.loading { " ... " } else { "Send" };
                let send_fill = if self.loading { PRIMARY_CONT.gamma_multiply(0.6) } else { PRIMARY_CONT };
                let send_btn = egui::Button::new(
                    RichText::new(send_lbl).color(ON_PRIM_CONT).size(14.0).strong()
                )
                .fill(send_fill)
                .stroke(Stroke::NONE)
                .rounding(SHAPE_FULL)
                .min_size(Vec2::new(68.0, 32.0));
                if ui.add_enabled(!self.loading, send_btn).clicked() {
                    self.send_request(ctx.clone());
                }

                // URL — fills remaining space
                Frame::none()
                    .fill(SURF)
                    .rounding(SHAPE_MEDIUM)
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        let req = self.cur_request_mut();
                        ui.add(egui::TextEdit::singleline(&mut req.url)
                            .hint_text("https://api.example.com/endpoint")
                            .text_color(ON_SURF)
                            .frame(false)
                            .desired_width(f32::INFINITY));
                    });
            });
        });

        ui.add_space(6.0);

        // Request sub-tabs
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let tabs = [
                (RequestTab::Params, "Params"),
                (RequestTab::Headers, "Headers"),
                (RequestTab::Body, "Body"),
                (RequestTab::Auth, "Auth"),
            ];
            for (variant, label) in tabs {
                draw_underline_tab(ui, &mut self.request_tab, variant, label);
            }

            // Count badges — M3 badge style
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let req = self.cur_request();
                let hcount = req.headers.iter().filter(|h| h.enabled && !h.key.is_empty()).count();
                let pcount = req.params.iter().filter(|p| p.enabled && !p.key.is_empty()).count();
                if hcount > 0 {
                    Frame::none().fill(SEC_CONT).rounding(SHAPE_FULL).inner_margin(Margin::symmetric(6, 1))
                        .show(ui, |ui| { ui.colored_label(SECONDARY, RichText::new(hcount.to_string()).size(11.0)); });
                }
                if pcount > 0 {
                    Frame::none().fill(SEC_CONT).rounding(SHAPE_FULL).inner_margin(Margin::symmetric(6, 1))
                        .show(ui, |ui| { ui.colored_label(SECONDARY, RichText::new(pcount.to_string()).size(11.0)); });
                }
            });
        });

        thin_separator(ui);

        match self.request_tab.clone() {
            RequestTab::Params  => self.draw_kv_table(ui, "params"),
            RequestTab::Headers => self.draw_kv_table(ui, "headers"),
            RequestTab::Body    => self.draw_body_tab(ui),
            RequestTab::Auth    => self.draw_auth_tab(ui),
        }
    }

    fn draw_kv_table(&mut self, ui: &mut Ui, which: &str) {
        let pairs = if which == "params" {
            &mut self.tabs[self.active_tab].request.params
        } else {
            &mut self.tabs[self.active_tab].request.headers
        };
        let mut to_delete: Option<usize> = None;

        // Column headers
        ui.horizontal(|ui| {
            ui.add_space(28.0);
            ui.colored_label(TEXT_DIM, RichText::new("KEY").size(10.5));
            ui.add_space(148.0);
            ui.colored_label(TEXT_DIM, RichText::new("VALUE").size(10.5));
        });

        for (i, kv) in pairs.iter_mut().enumerate() {
            let row_bg = if i % 2 == 0 { SURF_LOW } else { Color32::TRANSPARENT };
            Frame::none().fill(row_bg).rounding(SHAPE_XS).inner_margin(Margin::symmetric(4, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_height(28.0);
                        // Enabled toggle — painted circle, no widget chrome
                        let dot_col = if kv.enabled { PRIMARY } else { TEXT_DIM.gamma_multiply(0.5) };
                        let (toggle_resp, painter) = ui.allocate_painter(Vec2::new(20.0, 28.0), egui::Sense::click());
                        painter.circle_filled(toggle_resp.rect.center(), 4.0, dot_col);
                        if toggle_resp.clicked() { kv.enabled = !kv.enabled; }

                        ui.add(egui::TextEdit::singleline(&mut kv.key)
                            .hint_text("Key")
                            .text_color(if kv.enabled { ON_SURF } else { TEXT_DIM })
                            .frame(false)
                            .desired_width(150.0));

                        ui.add_space(8.0);

                        ui.add(egui::TextEdit::singleline(&mut kv.value)
                            .hint_text("Value")
                            .text_color(if kv.enabled { ON_SURF } else { TEXT_DIM })
                            .frame(false)
                            .desired_width(f32::INFINITY));

                        // Delete — painted ×, no button frame
                        let (del_resp, del_paint) = ui.allocate_painter(Vec2::new(20.0, 28.0), egui::Sense::click());
                        if del_resp.hovered() {
                            del_paint.circle_filled(del_resp.rect.center(), 10.0, SURF_HIGHEST);
                        }
                        del_paint.text(del_resp.rect.center(), egui::Align2::CENTER_CENTER, "×",
                            FontId::proportional(14.0), TEXT_DIM);
                        if del_resp.clicked() { to_delete = Some(i); }
                    });
                });
        }

        if let Some(i) = to_delete { pairs.remove(i); }
        ui.add_space(4.0);
        if ui.add(egui::Button::new(RichText::new("+ Add row").color(PRIMARY).size(12.5)).frame(false)).clicked() {
            pairs.push(KeyValue::new());
        }
    }

    fn draw_body_tab(&mut self, ui: &mut Ui) {
        let is_none = matches!(self.cur_request().body, BodyKind::None);
        let is_json = matches!(self.cur_request().body, BodyKind::RawJson(_));
        let is_text = matches!(self.cur_request().body, BodyKind::RawText(_));
        let is_form = matches!(self.cur_request().body, BodyKind::FormUrlEncoded(_));

        ui.horizontal(|ui| {
            if body_type_btn(ui, "none", is_none).clicked() { self.cur_request_mut().body = BodyKind::None; }
            if body_type_btn(ui, "raw JSON", is_json).clicked() {
                let prev = body_text(self.cur_request());
                self.cur_request_mut().body = BodyKind::RawJson(prev);
            }
            if body_type_btn(ui, "raw text", is_text).clicked() {
                let prev = body_text(self.cur_request());
                self.cur_request_mut().body = BodyKind::RawText(prev);
            }
            if body_type_btn(ui, "form", is_form).clicked() {
                self.cur_request_mut().body = BodyKind::FormUrlEncoded(vec![KeyValue::new()]);
            }
        });

        ui.add_space(4.0);

        match &mut self.tabs[self.active_tab].request.body {
            BodyKind::None => { ui.colored_label(TEXT_DIM, "This request has no body."); }
            BodyKind::RawJson(text) | BodyKind::RawText(text) => {
                egui::ScrollArea::vertical().max_height(140.0).id_salt("body_scroll").show(ui, |ui| {
                    ui.add(egui::TextEdit::multiline(text)
                        .code_editor().desired_rows(7).text_color(TEXT_BRIGHT).desired_width(f32::INFINITY));
                });
            }
            BodyKind::FormUrlEncoded(pairs) => {
                let mut to_delete: Option<usize> = None;
                egui::Grid::new("body_form").num_columns(4).striped(true).show(ui, |ui| {
                    ui.colored_label(TEXT_DIM, "");
                    ui.colored_label(TEXT_DIM, RichText::new("KEY").size(10.5).strong());
                    ui.colored_label(TEXT_DIM, RichText::new("VALUE").size(10.5).strong());
                    ui.label(""); ui.end_row();
                    for (i, kv) in pairs.iter_mut().enumerate() {
                        ui.push_id(i, |ui| {
                            ui.checkbox(&mut kv.enabled, "");
                            ui.add(egui::TextEdit::singleline(&mut kv.key).hint_text("Key").desired_width(160.0));
                            ui.add(egui::TextEdit::singleline(&mut kv.value).hint_text("Value").desired_width(190.0));
                            if ui.small_button(RichText::new("✕").color(TEXT_DIM)).clicked() { to_delete = Some(i); }
                        });
                        ui.end_row();
                    }
                });
                if let Some(i) = to_delete { pairs.remove(i); }
                if ui.add(egui::Button::new(RichText::new("+ Add row").color(ORANGE).size(12.0)).frame(false)).clicked() {
                    pairs.push(KeyValue::new());
                }
            }
        }
    }

    fn draw_auth_tab(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for (variant, label) in [
                (AuthKind::None, "No Auth"),
                (AuthKind::Bearer, "Bearer Token"),
                (AuthKind::Basic, "Basic Auth"),
                (AuthKind::ApiKeyHeader, "API Key (header)"),
                (AuthKind::ApiKeyQuery, "API Key (query)"),
            ] {
                let active = self.auth_kind == variant;
                if ui.selectable_label(active, RichText::new(label)
                    .color(if active { ORANGE } else { TEXT_DIM }).size(12.0)).clicked()
                {
                    self.auth_kind = variant;
                }
            }
        });
        ui.add_space(6.0);
        match self.auth_kind {
            AuthKind::None => { ui.colored_label(TEXT_DIM, "No authentication."); }
            AuthKind::Bearer => {
                ui.horizontal(|ui| {
                    ui.colored_label(TEXT_DIM, "Token");
                    ui.add(egui::TextEdit::singleline(&mut self.bearer_token).desired_width(f32::INFINITY));
                });
            }
            AuthKind::Basic => {
                egui::Grid::new("auth_basic").num_columns(2).show(ui, |ui| {
                    ui.colored_label(TEXT_DIM, "Username"); ui.text_edit_singleline(&mut self.basic_user); ui.end_row();
                    ui.colored_label(TEXT_DIM, "Password");
                    ui.add(egui::TextEdit::singleline(&mut self.basic_pass).password(true)); ui.end_row();
                });
            }
            AuthKind::ApiKeyHeader | AuthKind::ApiKeyQuery => {
                egui::Grid::new("auth_key").num_columns(2).show(ui, |ui| {
                    ui.colored_label(TEXT_DIM, "Key");   ui.text_edit_singleline(&mut self.apikey_key); ui.end_row();
                    ui.colored_label(TEXT_DIM, "Value"); ui.text_edit_singleline(&mut self.apikey_val); ui.end_row();
                });
            }
        }
    }

    // ── Response viewer ───────────────────────────────────────────────────────
    fn draw_response_panel(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        if self.loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.colored_label(TEXT_DIM, "Waiting for response…");
            });
            return;
        }
        if let Some(err) = &self.error.clone() {
            // M3 error container
            Frame::none()
                .fill(ERROR.gamma_multiply(0.12))
                .rounding(SHAPE_MEDIUM)
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.colored_label(ERROR, "✕");
                        ui.add_space(6.0);
                        ui.colored_label(ERROR, format!("{err}"));
                    });
                });
            return;
        }
        let Some(resp) = &self.response else {
            // M3 empty state
            ui.add_space(48.0);
            ui.vertical_centered(|ui| {
                ui.colored_label(TEXT_DIM, RichText::new("Enter a URL and click Send").size(14.0));
                ui.add_space(2.0);
                ui.colored_label(TEXT_DIM, RichText::new("to get a response").size(12.5));
            });
            return;
        };

        // M3 status bar row — left: tabs, right: status chips
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            draw_underline_tab(ui, &mut self.response_tab, ResponseTab::Body, "Pretty");
            draw_underline_tab(ui, &mut self.response_tab, ResponseTab::Raw, "Raw");
            draw_underline_tab(ui, &mut self.response_tab, ResponseTab::Headers, "Headers");

            // Right-align: copy button + M3 status/time/size chips
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let body_clone = resp.body.clone();
                if ui.add(
                    egui::Button::new(RichText::new("⎘ Copy").color(SECONDARY).size(12.0))
                        .fill(SEC_CONT)
                        .stroke(Stroke::NONE)
                        .rounding(SHAPE_FULL)
                        .min_size(Vec2::new(64.0, 24.0))
                ).clicked() {
                    ctx.copy_text(body_clone);
                }
                // M3 chip — size
                stat_chip(ui, format_size(resp.size_bytes), SURF_HIGHEST);
                // M3 chip — time
                stat_chip(ui, format!("{}ms", resp.elapsed_ms), SURF_HIGHEST);
                // M3 status chip — colored by status
                let sc = status_color(resp.status);
                Frame::none()
                    .fill(sc.gamma_multiply(0.18))
                    .rounding(SHAPE_FULL)
                    .inner_margin(Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.colored_label(sc, RichText::new(
                            format!("{} {}", resp.status, resp.status_text)
                        ).strong().size(12.5));
                    });
            });
        });

        thin_separator(ui);

        match self.response_tab {
            ResponseTab::Raw => {
                egui::ScrollArea::vertical().id_salt("resp_raw").show(ui, |ui| {
                    Frame::none().fill(SURF).rounding(SHAPE_MEDIUM).inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.add(egui::TextEdit::multiline(&mut resp.body.as_str())
                                .code_editor().desired_width(f32::INFINITY)
                                .text_color(ON_SURF_VAR).desired_rows(18));
                        });
                });
            }
            ResponseTab::Body => {
                let is_json = resp.content_type.contains("json");
                egui::ScrollArea::vertical().id_salt("resp_body").show(ui, |ui| {
                    if is_json {
                        draw_highlighted_json(ui, ctx, &resp.body);
                    } else {
                        Frame::none().fill(SURF).rounding(SHAPE_MEDIUM).inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                ui.add(egui::TextEdit::multiline(&mut resp.body.as_str())
                                    .code_editor().desired_width(f32::INFINITY)
                                    .text_color(TEXT_BRIGHT).desired_rows(18));
                            });
                    }
                });
            }
            ResponseTab::Headers => {
                egui::ScrollArea::vertical().id_salt("resp_hdrs").show(ui, |ui| {
                    egui::Grid::new("resp_hdrs_grid").num_columns(2).striped(true).show(ui, |ui| {
                        for (k, v) in &resp.headers.clone() {
                            ui.colored_label(Color32::from_rgb(179, 129, 255), k);
                            ui.colored_label(TEXT_BRIGHT, v);
                            ui.end_row();
                        }
                    });
                });
            }
        }
    }

    // ── Environment popover ───────────────────────────────────────────────────
    fn draw_env_toolbar(&mut self, ui: &mut Ui) {
        // Update badge — shown above env controls when a new version is available
        if let Some(ref ver) = self.update_available.clone() {
            ui.add_space(6.0);
            Frame::none()
                .fill(PRIMARY_CONT)
                .corner_radius(SHAPE_FULL)
                .inner_margin(Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.colored_label(ON_PRIM_CONT, RichText::new(format!("{ver} available")).size(11.0));
                        if ui.add(egui::Button::new(RichText::new("Download").color(PRIMARY).size(11.0))
                            .fill(Color32::TRANSPARENT).frame(false)).clicked()
                        {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(
                                "https://github.com/jithintm/rustman/releases/latest"
                            ));
                        }
                    });
                });
            ui.add_space(4.0);
        }

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            // Environment dropdown — small, text-only
            let env_names: Vec<String> = self.state.environments.iter().map(|e| e.name.clone()).collect();
            let env_label = env_names.get(self.state.active_env).map(|s| s.as_str()).unwrap_or("No Env");
            egui::ComboBox::from_id_salt("env_cb")
                .selected_text(RichText::new(env_label).color(ON_SURF_VAR).size(12.0))
                .width(120.0)
                .show_ui(ui, |ui| {
                    for (i, name) in env_names.iter().enumerate() {
                        ui.selectable_value(&mut self.state.active_env, i, name);
                    }
                });

            ui.add_space(4.0);

            if ui.add(egui::Button::new(RichText::new("Import").color(TEXT_DIM).size(12.0))
                .fill(Color32::TRANSPARENT).frame(false)).clicked()
            {
                self.import_open = !self.import_open;
                self.import_error = None;
            }
            if ui.add(egui::Button::new(RichText::new("Code").color(TEXT_DIM).size(12.0))
                .fill(Color32::TRANSPARENT).frame(false)).clicked()
            {
                self.codegen_open = !self.codegen_open;
                self.regenerate_code();
            }
            if ui.add(egui::Button::new(RichText::new("Save").color(TEXT_DIM).size(12.0))
                .fill(Color32::TRANSPARENT).frame(false)).clicked()
            {
                self.env_editor_open = !self.env_editor_open;
            }
        });
    }

    fn regenerate_code(&mut self) {
        let env = self.active_env().clone();
        let req = self.cur_request();
        self.codegen_output = match self.codegen_lang {
            CodegenLang::Curl => codegen::to_curl(req, &env),
            CodegenLang::Python => codegen::to_python(req, &env),
            CodegenLang::JavaScript => codegen::to_js_fetch(req, &env),
        };
    }

    fn draw_codegen_window(&mut self, ctx: &egui::Context) {
        if !self.codegen_open { return; }
        egui::Window::new("Code Snippet")
            .collapsible(false)
            .resizable(true)
            .default_width(560.0)
            .default_height(400.0)
            .show(ctx, |ui| {
                // Language selector
                ui.horizontal(|ui| {
                    let mut changed = false;
                    for (variant, label) in [
                        (CodegenLang::Curl, "cURL"),
                        (CodegenLang::Python, "Python"),
                        (CodegenLang::JavaScript, "JavaScript"),
                    ] {
                        let active = self.codegen_lang == variant;
                        if ui.selectable_label(active, RichText::new(label).color(if active { ORANGE } else { TEXT_DIM })).clicked() {
                            self.codegen_lang = variant;
                            changed = true;
                        }
                    }
                    if changed { self.regenerate_code(); }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Copy").clicked() {
                            ctx.copy_text(self.codegen_output.clone());
                        }
                    });
                });

                ui.separator();

                egui::ScrollArea::both().id_salt("codegen_scroll").show(ui, |ui| {
                    Frame::none().fill(INPUT_BG).rounding(4u8).inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.add(egui::TextEdit::multiline(&mut self.codegen_output.as_str())
                                .code_editor()
                                .desired_width(f32::INFINITY)
                                .text_color(TEXT_BRIGHT)
                                .desired_rows(18));
                        });
                });

                ui.add_space(4.0);
                if ui.button("Close").clicked() { self.codegen_open = false; }
            });
    }

    fn draw_import_window(&mut self, ctx: &egui::Context) {
        if !self.import_open { return; }
        egui::Window::new("Import")
            .collapsible(false)
            .resizable(true)
            .default_width(540.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let is_curl = self.import_kind == ImportKind::Curl;
                    let is_postman = self.import_kind == ImportKind::PostmanCollection;
                    ui.selectable_value(&mut self.import_kind, ImportKind::Curl,
                        RichText::new("cURL command").color(if is_curl { ORANGE } else { TEXT_DIM }));
                    ui.selectable_value(&mut self.import_kind, ImportKind::PostmanCollection,
                        RichText::new("Postman Collection JSON").color(if is_postman { ORANGE } else { TEXT_DIM }));
                });

                ui.add_space(8.0);

                let hint = match self.import_kind {
                    ImportKind::Curl => "Paste a curl command here…",
                    ImportKind::PostmanCollection => "Paste Postman Collection v2.1 JSON here…",
                };

                Frame::none().fill(FILL2).rounding(SHAPE_MEDIUM).inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical().max_height(200.0).id_salt("import_scroll").show(ui, |ui| {
                            ui.add(egui::TextEdit::multiline(&mut self.import_text)
                                .hint_text(hint)
                                .code_editor()
                                .desired_rows(9)
                                .desired_width(f32::INFINITY)
                                .text_color(ON_SURF)
                                .frame(false));
                        });
                    });

                if let Some(err) = &self.import_error {
                    ui.add_space(4.0);
                    ui.colored_label(ERROR, err);
                }

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let can_import = !self.import_text.trim().is_empty();
                    // macOS primary button: system blue, capsule shape
                    if ui.add_enabled(can_import,
                        egui::Button::new(RichText::new("Import").color(Color32::WHITE).size(13.0).strong())
                            .fill(BLUE_SEND)
                            .stroke(Stroke::NONE)
                            .rounding(SHAPE_FULL)
                            .min_size(Vec2::new(80.0, 28.0))
                    ).clicked() {
                        self.import_error = None;
                        match self.import_kind {
                            ImportKind::Curl => {
                                match codegen::from_curl(&self.import_text) {
                                    Ok(req) => { self.open_new_tab(req); self.import_text.clear(); self.import_open = false; }
                                    Err(e) => self.import_error = Some(e),
                                }
                            }
                            ImportKind::PostmanCollection => {
                                match codegen::import_collection_postman(&self.import_text) {
                                    Ok(col) => { self.state.collections.push(col); store::save(&self.state); self.import_text.clear(); self.import_open = false; }
                                    Err(e) => self.import_error = Some(e),
                                }
                            }
                        }
                    }
                    ui.add_space(8.0);
                    // macOS secondary button: neutral fill, capsule
                    if ui.add(
                        egui::Button::new(RichText::new("Cancel").color(ON_SURF).size(13.0))
                            .fill(FILL2)
                            .stroke(Stroke::NONE)
                            .rounding(SHAPE_FULL)
                            .min_size(Vec2::new(80.0, 28.0))
                    ).clicked() {
                        self.import_open = false;
                        self.import_text.clear();
                        self.import_error = None;
                    }
                });
            });
    }

    fn draw_export_collection(&mut self, ctx: &egui::Context) {
        // Export button is per-collection in the sidebar — handled inline there
        let _ = ctx;
    }
}

impl eframe::App for RustmanApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Poll update checker
        if self.update_available.is_none() {
            if let Some(ref rx) = self.update_rx {
                if let Ok(ver) = rx.try_recv() {
                    self.update_available = Some(ver);
                }
            }
        }

        // Poll HTTP result
        if let Ok(result) = self.rx.try_recv() {
            self.loading = false;
            match result {
                Ok(resp) => {
                    self.state.history.push(HistoryEntry {
                        request: self.cur_request().clone(),
                        status: resp.status,
                        elapsed_ms: resp.elapsed_ms,
                    });
                    if self.state.history.len() > 200 { self.state.history.drain(0..1); }
                    store::save(&self.state);
                    self.response = Some(resp);
                }
                Err(e) => self.error = Some(e),
            }
        }

        // ── Navigation Drawer (left sidebar — Ardia-style, no top bar) ─────────
        egui::SidePanel::left("sidebar")
            .frame(Frame::none()
                .fill(SURF_LOW)
                .inner_margin(Margin { left: 10, right: 10, top: 32, bottom: 14 }))
            .show_separator_line(false)
            .default_width(220.0)
            .min_width(160.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    self.draw_sidebar(ui);
                });
            });

        // ── Code generation + Import windows ────────────────────────────────
        self.draw_codegen_window(ctx);
        self.draw_import_window(ctx);

        // ── Environment editor popover (simple modal style) ───────────────────
        if self.env_editor_open {
            egui::Window::new("Environment & Save")
                .collapsible(false)
                .resizable(true)
                .default_width(380.0)
                .show(ctx, |ui| {
                    // Env selector
                    ui.horizontal(|ui| {
                        ui.colored_label(TEXT_DIM, "Environment:");
                        let names: Vec<_> = self.state.environments.iter().map(|e| e.name.clone()).collect();
                        egui::ComboBox::from_id_salt("env_win_cb")
                            .selected_text(names.get(self.state.active_env).map(|s| s.as_str()).unwrap_or("-"))
                            .show_ui(ui, |ui| {
                                for (i, n) in names.iter().enumerate() {
                                    ui.selectable_value(&mut self.state.active_env, i, n);
                                }
                            });
                        ui.text_edit_singleline(&mut self.new_env_name);
                        if ui.button("+ Add").clicked() && !self.new_env_name.is_empty() {
                            self.state.environments.push(Environment {
                                name: self.new_env_name.drain(..).collect(),
                                vars: Default::default(),
                            });
                            self.state.active_env = self.state.environments.len() - 1;
                            store::save(&self.state);
                        }
                    });

                    ui.separator();
                    let active = self.state.active_env;
                    if active < self.state.environments.len() {
                        let keys: Vec<String> = self.state.environments[active].vars.keys().cloned().collect();
                        let mut updated: Option<(String, String)> = None;
                        let mut to_del: Option<String> = None;

                        egui::Grid::new("env_vars").num_columns(3).striped(true).show(ui, |ui| {
                            ui.colored_label(TEXT_DIM, "Variable"); ui.colored_label(TEXT_DIM, "Value"); ui.label(""); ui.end_row();
                            for (i, k) in keys.iter().enumerate() {
                                let mut v = self.state.environments[active].vars[k].clone();
                                ui.push_id(i, |ui| {
                                    ui.colored_label(Color32::from_rgb(179, 129, 255), format!("{{{{{k}}}}}"));
                                    if ui.text_edit_singleline(&mut v).changed() { updated = Some((k.clone(), v)); }
                                    if ui.small_button("✕").clicked() { to_del = Some(k.clone()); }
                                });
                                ui.end_row();
                            }
                        });
                        if let Some((k, v)) = updated { self.state.environments[active].vars.insert(k, v); store::save(&self.state); }
                        if let Some(k) = to_del { self.state.environments[active].vars.remove(&k); store::save(&self.state); }

                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut self.env_var_buf.0).hint_text("key").desired_width(100.0));
                            ui.add(egui::TextEdit::singleline(&mut self.env_var_buf.1).hint_text("value").desired_width(120.0));
                            if ui.button("+ Add").clicked() && !self.env_var_buf.0.is_empty() {
                                let k: String = self.env_var_buf.0.drain(..).collect();
                                let v: String = self.env_var_buf.1.drain(..).collect();
                                self.state.environments[active].vars.insert(k, v);
                                store::save(&self.state);
                            }
                        });
                    }

                    ui.separator();
                    ui.colored_label(TEXT_DIM, "Save current request to collection:");
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("save_col_cb")
                            .selected_text(self.save_to_collection.and_then(|i| self.state.collections.get(i)).map(|c| c.name.as_str()).unwrap_or("— select —"))
                            .show_ui(ui, |ui| {
                                for (i, col) in self.state.collections.iter().enumerate() {
                                    ui.selectable_value(&mut self.save_to_collection, Some(i), &col.name);
                                }
                            });
                        ui.add(egui::TextEdit::singleline(&mut self.new_request_name).hint_text("Name").desired_width(100.0));
                        let can = self.save_to_collection.is_some();
                        if ui.add_enabled(can, egui::Button::new("Save").fill(BLUE_SEND)).clicked() {
                            if let Some(ci) = self.save_to_collection {
                                let mut req = self.tabs[self.active_tab].request.clone();
                                if !self.new_request_name.is_empty() { req.name.clone_from(&self.new_request_name); }
                                if let Some(col) = self.state.collections.get_mut(ci) {
                                    col.requests.push(req);
                                    self.tabs[self.active_tab].dirty = false;
                                    store::save(&self.state);
                                }
                            }
                        }
                    });

                    ui.add_space(4.0);
                    if ui.button("Close").clicked() { self.env_editor_open = false; }
                });
        }

        // ── Central panel (M3 Surface Container) ─────────────────────────────
        egui::CentralPanel::default()
            .frame(Frame::none().fill(SURF_MID).inner_margin(Margin { left: 16, right: 16, top: 32, bottom: 12 }))
            .show(ctx, |ui| {
                egui::TopBottomPanel::top("req_panel")
                    .frame(Frame::none())
                    .resizable(true)
                    .default_height(290.0)
                    .show_inside(ui, |ui| {
                        egui::ScrollArea::vertical().id_salt("req_scroll").show(ui, |ui| {
                            self.draw_request_panel(ui, ctx);
                        });
                    });

                ui.add_space(8.0);

                egui::CentralPanel::default()
                    .frame(Frame::none().fill(SURF_MID))
                    .show_inside(ui, |ui| {
                        self.draw_response_panel(ui, ctx);
                    });
            });
    }
}

// ── JSON syntax highlighting ──────────────────────────────────────────────────

fn draw_highlighted_json(ui: &mut Ui, ctx: &egui::Context, json: &str) {
    let mono = FontId::monospace(12.5);
    let lnum_font = FontId::monospace(11.0);

    Frame::none()
        .fill(SURF)
        .rounding(SHAPE_MEDIUM)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            egui::ScrollArea::horizontal().show(ui, |ui| {
                let lines: Vec<&str> = json.lines().collect();
                let total = lines.len();
                let gutter_width = if total < 10 { 20.0 } else if total < 100 { 28.0 } else { 36.0 };

                ui.horizontal_top(|ui| {
                    // Line number gutter
                    ui.vertical(|ui| {
                        ui.set_width(gutter_width);
                        for n in 1..=total {
                            ui.add(egui::Label::new(
                                LayoutJob::single_section(
                                    format!("{n}"),
                                    TextFormat { font_id: lnum_font.clone(), color: JSON_LNUM, ..Default::default() },
                                )
                            ).wrap_mode(egui::TextWrapMode::Extend));
                        }
                    });

                    ui.add_space(8.0);

                    // Highlighted body
                    ui.vertical(|ui| {
                        let job = build_json_highlight_job(json, &mono);
                        ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Extend));
                    });
                });
            });
        });
    let _ = ctx; // suppress unused
}

fn build_json_highlight_job(json: &str, font: &FontId) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut chars = json.chars().peekable();
    // Simple state machine: are we inside a key string or a value string?
    let mut in_string = false;
    let mut is_key = true; // next string token is a key (reset after colon)
    let mut escape = false;
    let mut buf = String::new();
    let mut after_colon = false; // next string is a value

    fn push(job: &mut LayoutJob, text: &str, color: Color32, font: &FontId) {
        if text.is_empty() { return; }
        job.append(text, 0.0, TextFormat { font_id: font.clone(), color, ..Default::default() });
    }

    while let Some(c) = chars.next() {
        if escape {
            buf.push(c);
            escape = false;
            continue;
        }
        if in_string {
            if c == '\\' {
                buf.push(c);
                escape = true;
            } else if c == '"' {
                buf.push('"');
                let color = if is_key { JSON_KEY } else { JSON_STR };
                push(&mut job, &buf, color, font);
                buf.clear();
                in_string = false;
                if is_key { is_key = false; } // after key, expect colon then value
            } else {
                buf.push(c);
            }
        } else {
            match c {
                '"' => {
                    // flush any pending buf
                    push(&mut job, &buf, JSON_PUNCT, font);
                    buf.clear();
                    buf.push('"');
                    in_string = true;
                    // is this a key? only if after_colon is false and we're in object context
                    // Simple heuristic: alternate key/value based on colon
                    if after_colon {
                        is_key = false;
                        after_colon = false;
                    } else {
                        is_key = true;
                    }
                }
                ':' => {
                    push(&mut job, &buf, JSON_PUNCT, font);
                    buf.clear();
                    push(&mut job, ":", JSON_PUNCT, font);
                    after_colon = true;
                    is_key = false;
                }
                ',' => {
                    push(&mut job, &buf, JSON_PUNCT, font);
                    buf.clear();
                    push(&mut job, ",", JSON_PUNCT, font);
                    // after comma in object, next string is a key
                    after_colon = false;
                    is_key = true;
                }
                '{' | '}' | '[' | ']' => {
                    // flush number/keyword
                    let trimmed = buf.trim();
                    if !trimmed.is_empty() {
                        let col = keyword_color(trimmed);
                        push(&mut job, trimmed, col, font);
                        // push any trailing whitespace
                        if buf.ends_with(' ') || buf.ends_with('\t') {
                            push(&mut job, " ", JSON_PUNCT, font);
                        }
                    } else {
                        push(&mut job, &buf, JSON_PUNCT, font);
                    }
                    buf.clear();
                    if c == '{' || c == '[' { is_key = true; after_colon = false; }
                    push(&mut job, &c.to_string(), JSON_PUNCT, font);
                }
                '\n' => {
                    // flush and emit newline
                    let trimmed = buf.trim();
                    if !trimmed.is_empty() {
                        let col = keyword_color(trimmed);
                        push(&mut job, trimmed, col, font);
                    } else if !buf.is_empty() {
                        push(&mut job, &buf, JSON_PUNCT, font);
                    }
                    buf.clear();
                    push(&mut job, "\n", JSON_PUNCT, font);
                }
                _ => { buf.push(c); }
            }
        }
    }
    // flush remainder
    if !buf.is_empty() {
        let trimmed = buf.trim();
        let col = if trimmed.is_empty() { JSON_PUNCT } else { keyword_color(trimmed) };
        push(&mut job, &buf, col, font);
    }
    job
}

fn keyword_color(s: &str) -> Color32 {
    match s.trim() {
        "true" | "false" | "null" => JSON_BOOL,
        s if s.parse::<f64>().is_ok() => JSON_NUM,
        _ => JSON_PUNCT,
    }
}

// ── Small helpers ─────────────────────────────────────────────────────────────

// M3 secondary tab — underline indicator with primary color
fn draw_underline_tab<T: PartialEq>(ui: &mut Ui, current: &mut T, variant: T, label: &str) {
    let active = *current == variant;
    let text = if active {
        RichText::new(label).color(PRIMARY).strong().size(13.0)
    } else {
        RichText::new(label).color(ON_SURF_VAR).size(13.0)
    };
    let r = ui.add(
        egui::Button::new(text)
            .fill(Color32::TRANSPARENT)
            .frame(false)
            .min_size(Vec2::new(0.0, 32.0))
    );
    if r.clicked() { *current = variant; }
    if active {
        let rect = r.rect;
        ui.painter().line_segment(
            [Pos2::new(rect.left() + 4.0, rect.bottom()), Pos2::new(rect.right() - 4.0, rect.bottom())],
            Stroke::new(2.5, PRIMARY),
        );
    }
}

// M3 Navigation Drawer tab — pill shape for sidebar tabs
fn m3_sidebar_tab(ui: &mut Ui, current: &mut SidebarTab, variant: SidebarTab, label: &str) {
    let active = *current == variant;
    let (fill, text_col) = if active {
        (PRIMARY_CONT, ON_PRIM_CONT)
    } else {
        (Color32::TRANSPARENT, ON_SURF_VAR)
    };
    let r = ui.add(
        egui::Button::new(RichText::new(label).size(12.5).color(text_col))
            .fill(fill)
            .stroke(Stroke::NONE)
            .rounding(SHAPE_FULL)
            .min_size(Vec2::new(80.0, 28.0))
    );
    if r.clicked() { *current = variant; }
}

fn body_type_btn(ui: &mut Ui, label: &str, active: bool) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(12.0).color(if active { ON_PRIM_CONT } else { ON_SURF_VAR }))
            .fill(if active { PRIMARY_CONT } else { Color32::TRANSPARENT })
            .stroke(if active { Stroke::NONE } else { Stroke::new(1.0, OUTLINE_VAR) })
            .rounding(SHAPE_FULL)
            .min_size(Vec2::new(0.0, 26.0))
    )
}

// M3 stat chip — small tonal chip for response metadata
fn stat_chip(ui: &mut Ui, text: impl Into<String>, fill: Color32) {
    Frame::none()
        .fill(fill)
        .rounding(SHAPE_FULL)
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.colored_label(ON_SURF_VAR, RichText::new(text.into()).size(11.5));
        });
}

fn body_text(req: &RequestSpec) -> String {
    match &req.body {
        BodyKind::RawJson(s) | BodyKind::RawText(s) => s.clone(),
        _ => String::new(),
    }
}

fn thin_separator(ui: &mut Ui) {
    ui.add_space(6.0);
}

fn format_size(bytes: usize) -> String {
    if bytes < 1024 { format!("{bytes} B") }
    else if bytes < 1024 * 1024 { format!("{:.2} KB", bytes as f64 / 1024.0) }
    else { format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0)) }
}

fn truncate(s: &str, max: usize) -> &str {
    if s.len() <= max { s } else { &s[..max] }
}
