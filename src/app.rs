use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use egui::{
    text::LayoutJob, Color32, FontId, Frame, Margin, Pos2, RichText, Stroke,
    TextFormat, Ui, Vec2,
};

use crate::codegen;
use crate::grpc::{GrpcClient, GrpcResponse};
use crate::http;
use crate::model::{
    Auth, BodyKind, Environment, Folder, GrpcServiceInfo, HistoryEntry, KeyValue,
    Method, Protocol, RequestSpec, ResponseData, Theme,
};
use crate::store::{self, AppState};

// ── Color constants (Navy+Orange default palette) ───────────────────────────
const BG:          Color32 = Color32::from_rgb(10,  10,  14);
const SURF:        Color32 = Color32::from_rgb(26,  28,  42);
const SURF_LOW:    Color32 = Color32::from_rgb(18,  20,  32);
const SURF_MID:    Color32 = Color32::from_rgb(10,  10,  14);
const SURF_HIGH:   Color32 = Color32::from_rgb(30,  34,  52);
const SURF_HIGHEST:Color32 = Color32::from_rgb(44,  48,  70);
const FILL:        Color32 = Color32::from_rgb(38,  40,  60);
const FILL2:       Color32 = Color32::from_rgb(28,  30,  46);

// Per-theme accent and sidebar colors are set via ctx.set_visuals + stored in ThemeState
const PRIMARY:        Color32 = Color32::from_rgb(255, 149,   0);
// 14% tint of PRIMARY on panel_bg (rgb(15,15,26)): precomputed so egui doesn't blend on wrong surface
const PRIMARY_CONT:   Color32 = Color32::from_rgb(49,  34,  22);
const ON_PRIM_CONT:   Color32 = Color32::from_rgb(255, 149,   0);
const SECONDARY:      Color32 = Color32::from_rgb(140, 148, 180);
const SEC_CONT:       Color32 = Color32::from_rgb(28,  30,  48);

const ON_SURF:     Color32 = Color32::from_rgb(228, 230, 240);
const ON_SURF_VAR: Color32 = Color32::from_rgb(120, 128, 160);
const OUTLINE:     Color32 = Color32::from_rgb(40,  44,  66);
const OUTLINE_VAR: Color32 = Color32::from_rgb(22,  24,  38);

const ERROR:   Color32 = Color32::from_rgb(255,  80,  70);
const SUCCESS: Color32 = Color32::from_rgb( 60, 220, 100);
const WARNING: Color32 = Color32::from_rgb(255, 214,  10);

const ORANGE:    Color32 = PRIMARY;
const BLUE_SEND: Color32 = Color32::from_rgb( 60, 150, 255);
const TEXT_DIM:  Color32 = Color32::from_rgb(70,  76, 106);
const TEXT_MID:  Color32 = ON_SURF_VAR;
const TEXT_BRIGHT: Color32 = ON_SURF;

const JSON_KEY:   Color32 = Color32::from_rgb(255, 159,  10);
const JSON_STR:   Color32 = Color32::from_rgb( 48, 209,  88);
const JSON_NUM:   Color32 = Color32::from_rgb( 10, 132, 255);
const JSON_BOOL:  Color32 = Color32::from_rgb(191,  90, 242);
const JSON_PUNCT: Color32 = Color32::from_rgb(174, 174, 178);
const JSON_LNUM:  Color32 = Color32::from_rgb( 72,  72,  74);

const SHAPE_FULL:   u8 = 20;
const SHAPE_LARGE:  u8 = 12;
const SHAPE_MEDIUM: u8 = 8;
const SHAPE_SMALL:  u8 = 6;
const SHAPE_XS:     u8 = 4;

// ── Per-theme accent colors ──────────────────────────────────────────────────

struct ThemePalette {
    accent: Color32,
    accent_cont: Color32,
    on_accent_cont: Color32,
    sidebar_bg: Color32,
    panel_bg: Color32,
    tab_active: Color32,
    tab_bar_bg: Color32,
}

fn theme_palette(theme: &Theme) -> ThemePalette {
    // accent_cont = 14% tint of accent (matches mockup rgba(accent, 0.14))
    // on_accent_cont = the accent color itself (for text/icons on the tint bg)
    match theme {
        Theme::NavyOrange => ThemePalette {
            accent: Color32::from_rgb(255, 149, 0),
            accent_cont: Color32::from_rgba_unmultiplied(255, 149, 0, 36),
            on_accent_cont: Color32::from_rgb(255, 149, 0),
            sidebar_bg: Color32::from_rgb(13, 13, 22),
            panel_bg: Color32::from_rgb(15, 15, 26),
            tab_active: Color32::from_rgba_unmultiplied(255, 255, 255, 10),
            tab_bar_bg: Color32::from_rgb(13, 13, 22),
        },
        Theme::SlateBlue => ThemePalette {
            accent: Color32::from_rgb(10, 132, 255),
            accent_cont: Color32::from_rgba_unmultiplied(10, 132, 255, 36),
            on_accent_cont: Color32::from_rgb(10, 132, 255),
            sidebar_bg: Color32::from_rgb(10, 14, 24),
            panel_bg: Color32::from_rgb(14, 18, 30),
            tab_active: Color32::from_rgba_unmultiplied(255, 255, 255, 10),
            tab_bar_bg: Color32::from_rgb(10, 14, 24),
        },
        Theme::BlackAmber => ThemePalette {
            accent: Color32::from_rgb(255, 196, 0),
            accent_cont: Color32::from_rgba_unmultiplied(255, 196, 0, 36),
            on_accent_cont: Color32::from_rgb(255, 196, 0),
            sidebar_bg: Color32::from_rgb(8, 8, 8),
            panel_bg: Color32::from_rgb(12, 12, 12),
            tab_active: Color32::from_rgba_unmultiplied(255, 255, 255, 10),
            tab_bar_bg: Color32::from_rgb(8, 8, 8),
        },
        Theme::EspressoPurple => ThemePalette {
            accent: Color32::from_rgb(191, 90, 242),
            accent_cont: Color32::from_rgba_unmultiplied(191, 90, 242, 36),
            on_accent_cont: Color32::from_rgb(191, 90, 242),
            sidebar_bg: Color32::from_rgb(14, 10, 18),
            panel_bg: Color32::from_rgb(18, 13, 24),
            tab_active: Color32::from_rgba_unmultiplied(255, 255, 255, 10),
            tab_bar_bg: Color32::from_rgb(14, 10, 18),
        },
    }
}

// ── Enums ────────────────────────────────────────────────────────────────────

#[derive(PartialEq, Clone)]
enum RequestTab { Params, Headers, Body, Auth }

#[derive(PartialEq, Clone)]
enum ResponseTab { Body, Raw, Headers }

#[derive(PartialEq, Clone)]
enum GrpcEditorTab { Message, Metadata }

#[derive(PartialEq, Clone)]
enum CodegenLang { Curl, Python, JavaScript }

#[derive(PartialEq, Clone)]
enum ImportKind { Curl, PostmanCollection }

#[derive(PartialEq, Clone)]
enum SidebarSection { Collections, History, Environments }

#[derive(PartialEq, Clone)]
enum AuthKind { None, Bearer, Basic, ApiKeyHeader, ApiKeyQuery }

#[derive(PartialEq, Clone)]
enum ResponseLayout { Stacked, SideBySide }

// ── Per-tab state ────────────────────────────────────────────────────────────

struct OpenTab {
    request: RequestSpec,
    dirty: bool,

    // Location in collection tree (for save-back)
    coll_idx: Option<usize>,
    folder_idx: Option<usize>,
    req_idx: Option<usize>,

    // REST state
    request_tab: RequestTab,
    response_tab: ResponseTab,
    response: Option<ResponseData>,
    error: Option<String>,
    loading: bool,
    rx: Option<Receiver<Result<ResponseData, String>>>,

    // Auth UI state (kept in sync with request.auth)
    auth_kind: AuthKind,
    bearer_token: String,
    basic_user: String,
    basic_pass: String,
    apikey_key: String,
    apikey_val: String,
    apikey_in_header: bool,

    // Body error (JSON parse)
    body_error: Option<String>,

    // gRPC state
    grpc_tab: GrpcEditorTab,
    grpc_response: Option<String>,
    grpc_error: Option<String>,
    grpc_loading: bool,
    grpc_rx: Option<Receiver<Result<GrpcResponse, String>>>,
    grpc_reflecting: bool,
    grpc_reflect_rx: Option<Receiver<Result<Vec<GrpcServiceInfo>, String>>>,
    grpc_importing: bool,
    grpc_import_rx: Option<Receiver<Result<Vec<GrpcServiceInfo>, String>>>,
    grpc_services: Vec<GrpcServiceInfo>,
    grpc_service_sel: usize,
    grpc_method_sel: usize,
}

impl OpenTab {
    fn new(request: RequestSpec) -> Self {
        let auth_kind = match &request.auth {
            Auth::None => AuthKind::None,
            Auth::Bearer(_) => AuthKind::Bearer,
            Auth::Basic { .. } => AuthKind::Basic,
            Auth::ApiKey { in_header: true, .. } => AuthKind::ApiKeyHeader,
            Auth::ApiKey { in_header: false, .. } => AuthKind::ApiKeyQuery,
        };
        let bearer_token = if let Auth::Bearer(t) = &request.auth { t.clone() } else { String::new() };
        let (basic_user, basic_pass) = if let Auth::Basic { username, password } = &request.auth {
            (username.clone(), password.clone())
        } else { (String::new(), String::new()) };
        let (apikey_key, apikey_val, apikey_in_header) = if let Auth::ApiKey { key, value, in_header } = &request.auth {
            (key.clone(), value.clone(), *in_header)
        } else { (String::new(), String::new(), true) };

        Self {
            request,
            dirty: false,
            coll_idx: None, folder_idx: None, req_idx: None,
            request_tab: RequestTab::Params,
            response_tab: ResponseTab::Body,
            response: None, error: None, loading: false, rx: None,
            auth_kind, bearer_token, basic_user, basic_pass,
            apikey_key, apikey_val, apikey_in_header,
            body_error: None,
            grpc_tab: GrpcEditorTab::Message,
            grpc_response: None, grpc_error: None,
            grpc_loading: false, grpc_rx: None,
            grpc_reflecting: false, grpc_reflect_rx: None,
            grpc_importing: false, grpc_import_rx: None,
            grpc_services: vec![],
            grpc_service_sel: 0, grpc_method_sel: 0,
        }
    }

    fn title(&self) -> String {
        if !self.request.name.is_empty() && self.request.name != "New Request" {
            truncate(&self.request.name, 20).to_string()
        } else if !self.request.url.is_empty() {
            truncate(&self.request.url, 20).to_string()
        } else {
            "New Request".to_string()
        }
    }
}

// ── App ───────────────────────────────────────────────────────────────────────

pub struct RustmanApp {
    tabs: Vec<OpenTab>,
    active_tab: usize,

    sidebar_section: SidebarSection,
    response_layout: ResponseLayout,
    theme: Theme,
    show_settings: bool,

    state: AppState,
    grpc_client: GrpcClient,

    // Sidebar search
    sidebar_search: String,

    // Environment editor
    env_editor_open: bool,
    new_env_name: String,
    env_var_buf: (String, String),

    // Collections
    new_collection_name: String,
    new_folder_name: String,
    new_folder_coll: Option<usize>,
    save_to_collection: Option<usize>,
    save_to_folder: Option<usize>,
    new_request_name: String,

    // Codegen
    codegen_open: bool,
    codegen_lang: CodegenLang,
    codegen_output: String,

    // Import
    import_open: bool,
    import_text: String,
    import_error: Option<String>,
    import_kind: ImportKind,

    // Update checker
    update_available: Option<String>,
    update_rx: Option<Receiver<String>>,
}

impl RustmanApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let state = store::load();

        let mut v = egui::Visuals::dark();
        v.panel_fill         = BG;
        v.window_fill        = SURF;
        v.faint_bg_color     = SURF_LOW;
        v.extreme_bg_color   = FILL;
        v.window_stroke      = Stroke::NONE;
        v.popup_shadow       = egui::Shadow::NONE;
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
        v.widgets.open.bg_fill             = FILL2;
        v.widgets.open.bg_stroke           = Stroke::NONE;  // removes yellow ring on open ComboBox
        v.widgets.open.fg_stroke           = Stroke::new(1.0_f32, ON_SURF);
        // Neutral selection highlight — orange on SURF bg would composite to brownish amber
        v.selection.bg_fill  = Color32::from_rgb(45, 47, 65);
        v.selection.stroke   = Stroke::NONE;
        v.hyperlink_color    = BLUE_SEND;
        cc.egui_ctx.set_visuals(v);

        let mut s = (*cc.egui_ctx.style()).clone();
        s.text_styles.insert(egui::TextStyle::Body,     FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Small,    FontId::proportional(12.0));
        s.text_styles.insert(egui::TextStyle::Button,   FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Heading,  FontId::proportional(16.0));
        s.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(13.0));
        s.spacing.item_spacing   = Vec2::new(8.0, 6.0);
        s.spacing.button_padding = Vec2::new(16.0, 8.0);
        s.spacing.window_margin  = Margin::same(16);
        s.spacing.scroll = egui::style::ScrollStyle::solid();
        cc.egui_ctx.set_style(s);

        let mut app = Self {
            tabs: vec![OpenTab::new(RequestSpec::default())],
            active_tab: 0,
            sidebar_section: SidebarSection::Collections,
            response_layout: ResponseLayout::Stacked,
            theme: Theme::NavyOrange,
            show_settings: false,
            state,
            grpc_client: GrpcClient::new(),
            sidebar_search: String::new(),
            env_editor_open: false,
            new_env_name: String::new(),
            env_var_buf: (String::new(), String::new()),
            new_collection_name: String::new(),
            new_folder_name: String::new(),
            new_folder_coll: None,
            save_to_collection: None,
            save_to_folder: None,
            new_request_name: String::new(),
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

    fn active_env(&self) -> &Environment {
        self.state.environments.get(self.state.active_env)
            .unwrap_or(&self.state.environments[0])
    }

    fn open_new_tab(&mut self, req: RequestSpec) {
        // Check if already open
        if let Some(i) = self.tabs.iter().position(|t| {
            t.request.name == req.name && t.request.url == req.url
        }) {
            self.active_tab = i;
            return;
        }
        self.tabs.push(OpenTab::new(req));
        self.active_tab = self.tabs.len() - 1;
    }

    fn poll_channels(&mut self) {
        let mut new_history: Vec<HistoryEntry> = vec![];

        for tab in &mut self.tabs {
            // REST response
            if let Some(rx) = &tab.rx {
                if let Ok(result) = rx.try_recv() {
                    tab.loading = false;
                    match result {
                        Ok(resp) => {
                            new_history.push(HistoryEntry {
                                request: tab.request.clone(),
                                status: resp.status,
                                elapsed_ms: resp.elapsed_ms,
                            });
                            tab.response = Some(resp);
                        }
                        Err(e) => tab.error = Some(e),
                    }
                }
            }
            // gRPC reflection
            if let Some(rx) = &tab.grpc_reflect_rx {
                if let Ok(result) = rx.try_recv() {
                    tab.grpc_reflecting = false;
                    match result {
                        Ok(svcs) => {
                            tab.grpc_services = svcs;
                            tab.grpc_service_sel = 0;
                            tab.grpc_method_sel = 0;
                            if let Some(svc) = tab.grpc_services.first() {
                                tab.request.grpc.service = svc.name.clone();
                                if let Some(m) = svc.methods.first() {
                                    tab.request.grpc.method = m.name.clone();
                                    tab.request.grpc.message = m.sample_json.clone();
                                }
                            }
                        }
                        Err(e) => tab.grpc_error = Some(e),
                    }
                }
            }
            // gRPC proto import
            if let Some(rx) = &tab.grpc_import_rx {
                if let Ok(result) = rx.try_recv() {
                    tab.grpc_importing = false;
                    match result {
                        Ok(svcs) => {
                            tab.grpc_services = svcs;
                            tab.grpc_service_sel = 0;
                            tab.grpc_method_sel = 0;
                            if let Some(svc) = tab.grpc_services.first() {
                                tab.request.grpc.service = svc.name.clone();
                                if let Some(m) = svc.methods.first() {
                                    tab.request.grpc.method = m.name.clone();
                                    tab.request.grpc.message = m.sample_json.clone();
                                }
                            }
                        }
                        Err(e) => tab.grpc_error = Some(e),
                    }
                }
            }
            // gRPC call response
            if let Some(rx) = &tab.grpc_rx {
                if let Ok(result) = rx.try_recv() {
                    tab.grpc_loading = false;
                    match result {
                        Ok(resp) => {
                            let pretty = try_prettify_json(&resp.body)
                                .unwrap_or(resp.body.clone());
                            tab.grpc_response = Some(format!(
                                "// {}ms\n{}", resp.duration_ms, pretty
                            ));
                        }
                        Err(e) => tab.grpc_error = Some(e),
                    }
                }
            }
        }

        for entry in new_history {
            self.state.history.push(entry);
            if self.state.history.len() > 200 {
                self.state.history.drain(0..1);
            }
        }
        if !self.state.history.is_empty() {
            // Only save when history changed (tracked by poll)
        }
    }

    // ── Tab bar ──────────────────────────────────────────────────────────────

    fn draw_tabbar(&mut self, ui: &mut Ui, palette: &ThemePalette) {
        // Add window drag region for traffic lights area (macOS)
        let drag_rect = egui::Rect::from_min_size(ui.min_rect().min, Vec2::new(80.0, 40.0));
        let drag_resp = ui.interact(drag_rect, ui.id().with("win_drag"), egui::Sense::drag());
        if drag_resp.dragged() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }

        let mut close_tab: Option<usize> = None;

        ui.horizontal(|ui| {
            ui.add_space(80.0); // space for traffic lights

            // Collect tab display info
            let tab_data: Vec<(String, Color32, bool, bool)> = self.tabs.iter().enumerate().map(|(i, tab)| {
                let active = i == self.active_tab;
                let mc = if tab.request.protocol == Protocol::Rest {
                    method_color(&tab.request.method)
                } else {
                    palette.accent
                };
                (tab.title(), mc, active, tab.dirty)
            }).collect();

            let mut new_active: Option<usize> = None;

            for (i, (tab_name, mc, active, dirty)) in tab_data.into_iter().enumerate() {
                ui.push_id(i, |ui| {
                    let fill = if active { palette.tab_active } else { Color32::TRANSPARENT };
                    let hover_fill = if active { palette.tab_active } else { SURF_LOW };

                    let resp = Frame::none()
                        .fill(fill)
                        .corner_radius(SHAPE_SMALL)
                        .inner_margin(Margin { left: 10, right: 8, top: 3, bottom: 3 })
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.set_height(24.0);
                                let dot = if dirty { "●" } else { "·" };
                                ui.colored_label(mc, dot);
                                ui.add_space(2.0);
                                ui.colored_label(
                                    if active { ON_SURF } else { TEXT_MID },
                                    RichText::new(&tab_name).size(12.5),
                                );
                                // Close button — always show on hover, always on active
                                let show_close = active || ui.rect_contains_pointer(ui.max_rect());
                                if show_close {
                                    ui.add_space(4.0);
                                    if ui.add(
                                        egui::Label::new(RichText::new("×").color(TEXT_DIM).size(14.0))
                                            .sense(egui::Sense::click())
                                    ).clicked() {
                                        close_tab = Some(i);
                                    }
                                }
                            });
                        });

                    // Handle hover fill
                    if !active && resp.response.hovered() {
                        ui.painter().rect_filled(resp.response.rect, SHAPE_MEDIUM, hover_fill);
                    }

                    if resp.response.clicked() {
                        new_active = Some(i);
                    }
                });
            }

            if let Some(i) = new_active { self.active_tab = i; }

            // New tab button
            ui.add_space(4.0);
            if ui.add(
                egui::Button::new(RichText::new("+").color(TEXT_DIM).size(16.0))
                    .fill(Color32::TRANSPARENT)
                    .frame(false)
                    .min_size(Vec2::new(28.0, 28.0)),
            ).clicked() {
                self.tabs.push(OpenTab::new(RequestSpec::default()));
                self.active_tab = self.tabs.len() - 1;
            }

            // Right side: env pill (rightmost) + protocol switcher — matches mockup layout
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(12.0);

                // Env pill — rightmost, like mockup
                let env_names: Vec<String> = self.state.environments.iter().map(|e| e.name.clone()).collect();
                let env_label = env_names.get(self.state.active_env).cloned().unwrap_or_else(|| "No Environment".into());
                Frame::none()
                    .fill(FILL2)
                    .corner_radius(SHAPE_FULL)
                    .inner_margin(Margin { left: 10, right: 10, top: 3, bottom: 3 })
                    .show(ui, |ui| {
                        // In RTL context: add ComboBox first (rightmost), dot second (leftmost)
                        // → visual result is [• dev ▼] with dot on the left
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            egui::ComboBox::from_id_salt("env_tabbar_pill")
                                .selected_text(RichText::new(&env_label).color(TEXT_MID).size(11.0))
                                .width(90.0)
                                .show_ui(ui, |ui| {
                                    for (i, name) in env_names.iter().enumerate() {
                                        ui.selectable_value(&mut self.state.active_env, i, name);
                                    }
                                    ui.separator();
                                    if ui.selectable_label(false, "+ Edit environments").clicked() {
                                        self.env_editor_open = true;
                                    }
                                });
                            let (dot_r, _) = ui.allocate_exact_size(Vec2::splat(6.0), egui::Sense::hover());
                            ui.painter().circle_filled(dot_r.center(), 3.0, Color32::from_rgb(48, 209, 88));
                        });
                    });

                ui.add_space(6.0);

                // Protocol switcher: REST | gRPC — left of env pill
                // In RTL layout: add gRPC first (rightmost), then REST (leftmost)
                // Visually reads: REST | gRPC left-to-right
                let cur_proto = if self.tabs.is_empty() { Protocol::Rest } else { self.tabs[self.active_tab].request.protocol.clone() };
                let is_rest = cur_proto == Protocol::Rest;
                Frame::none()
                    .fill(FILL2)
                    .corner_radius(SHAPE_MEDIUM)
                    .inner_margin(Margin::symmetric(2, 2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            // In RTL: gRPC added first = right side visually
                            if ui.add(
                                egui::Button::new(RichText::new("gRPC").size(11.0).color(if !is_rest { palette.on_accent_cont } else { TEXT_DIM }))
                                    .fill(if !is_rest { PRIMARY_CONT } else { Color32::TRANSPARENT })
                                    .stroke(Stroke::NONE)
                                    .corner_radius(SHAPE_MEDIUM)
                                    .min_size(Vec2::new(44.0, 22.0)),
                            ).clicked() && is_rest && !self.tabs.is_empty() {
                                self.tabs[self.active_tab].request.protocol = Protocol::Grpc;
                            }
                            // REST added second = left side visually
                            if ui.add(
                                egui::Button::new(RichText::new("REST").size(11.0).color(if is_rest { palette.on_accent_cont } else { TEXT_DIM }))
                                    .fill(if is_rest { PRIMARY_CONT } else { Color32::TRANSPARENT })
                                    .stroke(Stroke::NONE)
                                    .corner_radius(SHAPE_MEDIUM)
                                    .min_size(Vec2::new(44.0, 22.0)),
                            ).clicked() && !is_rest && !self.tabs.is_empty() {
                                self.tabs[self.active_tab].request.protocol = Protocol::Rest;
                            }
                        });
                    });
            });
        });

        if let Some(i) = close_tab {
            if self.tabs.len() > 1 {
                self.tabs.remove(i);
                if self.active_tab >= self.tabs.len() {
                    self.active_tab = self.tabs.len() - 1;
                }
            }
        }
    }

    // ── Icon rail ────────────────────────────────────────────────────────────

    fn draw_icon_rail(&mut self, ui: &mut Ui, palette: &ThemePalette) {
        ui.add_space(8.0);
        // Orange logo dot
        let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
        ui.painter().circle_filled(r.center(), 4.0, palette.accent);
        ui.add_space(10.0);

        let sections = [
            (SidebarSection::Collections, "collections"),
            (SidebarSection::History, "history"),
            (SidebarSection::Environments, "envs"),
        ];

        for (section, id) in &sections {
            let active = self.sidebar_section == *section;
            let col = if active { palette.accent } else { TEXT_DIM };
            // Use PRIMARY_CONT (precomputed opaque 14% tint) — semi-transparent composites oddly on sidebar bg
            let fill = if active { PRIMARY_CONT } else { Color32::TRANSPARENT };

            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(36.0), egui::Sense::click());
            if ui.is_rect_visible(rect) {
                // hover/active background
                let hover_fill = if resp.hovered() && !active {
                    Color32::from_white_alpha(8)
                } else { fill };
                ui.painter().rect_filled(rect, SHAPE_MEDIUM, hover_fill);

                let c = rect.center();
                let p = ui.painter();
                match id {
                    &"collections" => {
                        // Bullseye: inner filled dot + outer circle ring
                        p.circle_filled(c, 3.0, col);
                        p.circle_stroke(c, 6.0, Stroke::new(1.3, col));
                        // dashed effect: two tiny gaps (erase with bg color)
                        let bg = palette.tab_bar_bg;
                        p.line_segment([c + Vec2::new(-6.5, 0.0), c + Vec2::new(-5.3, 0.0)], Stroke::new(1.5, bg));
                        p.line_segment([c + Vec2::new(5.3, 0.0), c + Vec2::new(6.5, 0.0)], Stroke::new(1.5, bg));
                        p.line_segment([c + Vec2::new(0.0, -6.5), c + Vec2::new(0.0, -5.3)], Stroke::new(1.5, bg));
                        p.line_segment([c + Vec2::new(0.0, 5.3), c + Vec2::new(0.0, 6.5)], Stroke::new(1.5, bg));
                    }
                    &"history" => {
                        // Clock: circle + hands
                        p.circle_stroke(c, 5.5, Stroke::new(1.4, col));
                        p.line_segment([c, c + Vec2::new(0.0, -3.5)], Stroke::new(1.4, col));
                        p.line_segment([c, c + Vec2::new(2.0, 1.5)], Stroke::new(1.4, col));
                    }
                    &"envs" => {
                        // Three horizontal lines (env vars)
                        let st = Stroke::new(1.4, col);
                        p.line_segment([c + Vec2::new(-5.0, -4.0), c + Vec2::new(5.0, -4.0)], st);
                        p.line_segment([c + Vec2::new(-5.0, 0.0), c + Vec2::new(3.0, 0.0)], st);
                        p.line_segment([c + Vec2::new(-5.0, 4.0), c + Vec2::new(5.0, 4.0)], st);
                    }
                    _ => {}
                }
            }

            if resp.clicked() {
                self.sidebar_section = section.clone();
            }
            ui.add_space(2.0);
        }

        // Settings gear at bottom
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
            ui.add_space(10.0);
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(36.0), egui::Sense::click());
            if ui.is_rect_visible(rect) {
                if resp.hovered() {
                    ui.painter().rect_filled(rect, SHAPE_MEDIUM, Color32::from_white_alpha(8));
                }
                let c = rect.center();
                let p = ui.painter();
                p.circle_stroke(c, 2.5, Stroke::new(1.4, TEXT_DIM));
                for i in 0..8 {
                    let angle = i as f32 * std::f32::consts::PI / 4.0;
                    let inner = c + Vec2::new(angle.cos(), angle.sin()) * 4.2;
                    let outer = c + Vec2::new(angle.cos(), angle.sin()) * 6.0;
                    p.line_segment([inner, outer], Stroke::new(1.4, TEXT_DIM));
                }
            }
            if resp.clicked() { self.show_settings = !self.show_settings; }
        });
    }

    // ── Collection tree ──────────────────────────────────────────────────────

    fn draw_collection_tree(&mut self, ui: &mut Ui, palette: &ThemePalette) {
        // Header: "Collections" title + "+" new collection button
        ui.horizontal(|ui| {
            ui.colored_label(ON_SURF, RichText::new("Collections").strong().size(13.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(
                    egui::Button::new(RichText::new("+").color(palette.accent).size(18.0))
                        .fill(Color32::TRANSPARENT).frame(false),
                ).on_hover_text("New collection").clicked() {
                    self.new_collection_name = "New Collection".into();
                    let name: String = self.new_collection_name.drain(..).collect();
                    self.state.collections.push(crate::model::Collection::new(name));
                    store::save(&self.state);
                }
            });
        });

        ui.add_space(6.0);

        // Search bar
        Frame::none()
            .fill(FILL2)
            .corner_radius(SHAPE_FULL)
            .inner_margin(Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.sidebar_search)
                        .hint_text("Search…")
                        .frame(false)
                        .text_color(ON_SURF)
                        .desired_width(f32::INFINITY),
                );
            });

        ui.add_space(6.0);
        let filter = self.sidebar_search.to_lowercase();

        // Active tab's request identity (for sidebar highlight)
        let active_name = self.tabs.get(self.active_tab).map(|t| t.request.name.clone()).unwrap_or_default();
        let active_url  = self.tabs.get(self.active_tab).map(|t| t.request.url.clone()).unwrap_or_default();

        // Collect actions to execute after the UI loop
        let mut load_req: Option<RequestSpec> = None;
        let mut del_col: Option<usize> = None;
        let mut del_folder: Option<(usize, usize)> = None;
        let mut del_req_root: Option<(usize, usize)> = None;
        let mut del_req_folder: Option<(usize, usize, usize)> = None;
        let mut export_col: Option<usize> = None;

        // Pre-collect collection display data
        let coll_count = self.state.collections.len();
        let coll_data: Vec<(usize, String, bool, usize, Vec<(usize, String, Vec<(usize, String, String)>)>, Vec<(usize, String, String)>)> =
            (0..coll_count).map(|ci| {
                let col = &self.state.collections[ci];
                let folders: Vec<(usize, String, Vec<(usize, String, String)>)> = col.folders.iter().enumerate()
                    .map(|(fi, f)| {
                        let reqs: Vec<(usize, String, String)> = f.requests.iter().enumerate()
                            .map(|(ri, r)| (ri, r.name.clone(), r.method.as_str().to_string()))
                            .collect();
                        (fi, f.name.clone(), reqs)
                    })
                    .collect();
                let root_reqs: Vec<(usize, String, String)> = col.requests.iter().enumerate()
                    .map(|(ri, r)| (ri, r.name.clone(), r.method.as_str().to_string()))
                    .collect();
                (ci, col.name.clone(), col.expanded, col.color_idx, folders, root_reqs)
            })
            .collect();

        egui::ScrollArea::vertical().id_salt("coll_scroll").show(ui, |ui| {
            for (ci, coll_name, coll_expanded, _color_idx, folders, root_reqs) in &coll_data {
                let ci = *ci;
                let coll_expanded = *coll_expanded;

                ui.push_id(ci, |ui| {
                    // Collection header — single row: arrow + dot + name + actions (right)
                    let coll_colors = [
                        Color32::from_rgb(255, 149,   0), // orange
                        Color32::from_rgb(10,  132, 255), // blue
                        Color32::from_rgb(191,  90, 242), // purple
                        Color32::from_rgb(48,  209,  88), // green
                    ];
                    let dot_color = coll_colors[_color_idx % coll_colors.len()];
                    let header_resp = ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        draw_caret(ui, coll_expanded, TEXT_DIM);
                        // Colored square dot
                        let (dr, _) = ui.allocate_exact_size(Vec2::new(10.0, 10.0), egui::Sense::hover());
                        ui.painter().rect_filled(dr, 2.0, dot_color);
                        ui.colored_label(ON_SURF, RichText::new(coll_name).strong().size(12.5));
                        // Right-aligned action buttons
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            if ui.add(egui::Button::new(RichText::new("×").color(TEXT_DIM).size(13.0))
                                .fill(Color32::TRANSPARENT).frame(false))
                                .on_hover_text("Delete").clicked() { del_col = Some(ci); }
                        });
                    });

                    if header_resp.response.interact(egui::Sense::click()).clicked() {
                        self.state.collections[ci].expanded = !self.state.collections[ci].expanded;
                    }

                    if coll_expanded {
                        // Folders
                        for (fi, folder_name, folder_reqs) in folders {
                            let fi = *fi;
                            ui.push_id(fi + 1000, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    ui.add_space(12.0);
                                    draw_caret(ui, true, TEXT_DIM); // folders always "open" visually
                                    ui.colored_label(TEXT_MID, RichText::new(folder_name).size(12.0));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.add(egui::Button::new(RichText::new("×").color(TEXT_DIM).size(13.0))
                                            .fill(Color32::TRANSPARENT).frame(false))
                                            .on_hover_text("Delete folder").clicked() { del_folder = Some((ci, fi)); }
                                    });
                                });
                                for (ri, req_name, req_method) in folder_reqs {
                                    let ri = *ri;
                                    if !filter.is_empty()
                                        && !req_name.to_lowercase().contains(&filter)
                                    { continue; }
                                    let is_active_req = !active_name.is_empty() && active_name == *req_name
                                        || (!active_url.is_empty() && active_url == self.state.collections[ci].folders[fi].requests[ri].url);
                                    ui.push_id(ri + 2000, |ui| {
                                        let resp = ui.horizontal(|ui| {
                                            ui.add_space(24.0);
                                            let mc = method_color_from_str(req_method);
                                            ui.colored_label(mc, RichText::new(req_method).size(9.5).strong());
                                            if ui.add(
                                                egui::Label::new(
                                                    RichText::new(req_name).color(if is_active_req { ON_SURF } else { TEXT_MID }).size(12.0)
                                                ).sense(egui::Sense::click())
                                            ).clicked() {
                                                load_req = Some(self.state.collections[ci].folders[fi].requests[ri].clone());
                                            }
                                            if ui.add(egui::Button::new(RichText::new("×").color(TEXT_DIM).size(13.0))
                                                .fill(Color32::TRANSPARENT).frame(false))
                                                .on_hover_text("Remove").clicked() { del_req_folder = Some((ci, fi, ri)); }
                                        });
                                        if is_active_req {
                                            let r = resp.response.rect;
                                            let tint = Color32::from_rgba_unmultiplied(255, 149, 0, 18);
                                            ui.painter().rect_filled(r, 3u8, tint);
                                            ui.painter().line_segment(
                                                [Pos2::new(r.left(), r.top()), Pos2::new(r.left(), r.bottom())],
                                                Stroke::new(2.0, PRIMARY),
                                            );
                                        }
                                    });
                                }
                            });
                        }

                        // Root requests
                        for (ri, req_name, req_method) in root_reqs {
                            let ri = *ri;
                            if !filter.is_empty() && !req_name.to_lowercase().contains(&filter) {
                                continue;
                            }
                            let is_active_req = !active_name.is_empty() && active_name == *req_name
                                || (!active_url.is_empty() && active_url == self.state.collections[ci].requests[ri].url);
                            ui.push_id(ri + 3000, |ui| {
                                let resp = ui.horizontal(|ui| {
                                    ui.add_space(12.0);
                                    let mc = method_color_from_str(req_method);
                                    ui.colored_label(mc, RichText::new(req_method).size(9.5).strong());
                                    if ui.add(
                                        egui::Label::new(
                                            RichText::new(req_name).color(if is_active_req { ON_SURF } else { TEXT_MID }).size(12.0)
                                        ).sense(egui::Sense::click())
                                    ).clicked() {
                                        load_req = Some(self.state.collections[ci].requests[ri].clone());
                                    }
                                    if ui.add(egui::Button::new(RichText::new("×").color(TEXT_DIM).size(13.0))
                                        .fill(Color32::TRANSPARENT).frame(false))
                                        .on_hover_text("Remove").clicked() { del_req_root = Some((ci, ri)); }
                                });
                                if is_active_req {
                                    let r = resp.response.rect;
                                    let tint = Color32::from_rgba_unmultiplied(255, 149, 0, 18);
                                    ui.painter().rect_filled(r, 3u8, tint);
                                    ui.painter().line_segment(
                                        [Pos2::new(r.left(), r.top()), Pos2::new(r.left(), r.bottom())],
                                        Stroke::new(2.0, PRIMARY),
                                    );
                                }
                            });
                        }
                    }
                });
                ui.add_space(2.0);
            }
        });

        // Apply actions
        if let Some(req) = load_req { self.open_new_tab(req); }
        if let Some(ci) = del_col { self.state.collections.remove(ci); store::save(&self.state); }
        if let Some((ci, fi)) = del_folder { self.state.collections[ci].folders.remove(fi); store::save(&self.state); }
        if let Some((ci, ri)) = del_req_root { self.state.collections[ci].requests.remove(ri); store::save(&self.state); }
        if let Some((ci, fi, ri)) = del_req_folder { self.state.collections[ci].folders[fi].requests.remove(ri); store::save(&self.state); }
        if let Some(ci) = export_col {
            if let Some(col) = self.state.collections.get(ci) {
                let json = codegen::export_collection_postman(col);
                let filename = format!("{}.postman_collection.json", col.name.replace(' ', "_").replace('/', "_"));
                let path = std::path::Path::new(&std::env::var("HOME").unwrap_or(".".into()))
                    .join("Downloads").join(&filename);
                let _ = std::fs::write(&path, &json);
            }
        }
    }

    // ── History panel ────────────────────────────────────────────────────────

    fn draw_history_panel(&mut self, ui: &mut Ui) {
        let filter = self.sidebar_search.to_lowercase();
        let mut load: Option<RequestSpec> = None;
        let mut clear = false;

        egui::ScrollArea::vertical().id_salt("hist_scroll").show(ui, |ui| {
            for (i, entry) in self.state.history.iter().enumerate().rev().take(100) {
                if !filter.is_empty() && !entry.request.url.to_lowercase().contains(&filter) {
                    continue;
                }
                ui.push_id(i, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_height(32.0);
                        let mc = method_color(&entry.request.method);
                        Frame::none()
                            .fill(mc.gamma_multiply(0.18))
                            .corner_radius(SHAPE_XS)
                            .inner_margin(Margin::symmetric(4, 2))
                            .show(ui, |ui| {
                                ui.colored_label(mc, RichText::new(entry.request.method.as_str()).size(10.0).strong());
                            });
                        ui.add_space(4.0);
                        if ui.add(
                            egui::Label::new(
                                RichText::new(truncate(&entry.request.url, 20)).color(TEXT_MID).size(12.0)
                            ).sense(egui::Sense::click())
                        ).clicked() {
                            load = Some(entry.request.clone());
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.colored_label(status_color(entry.status), RichText::new(entry.status.to_string()).size(11.0));
                        });
                    });
                });
            }
            if !self.state.history.is_empty() {
                ui.add_space(8.0);
                if ui.add(
                    egui::Button::new(RichText::new("Clear history").color(ERROR).size(12.0))
                        .fill(Color32::TRANSPARENT).frame(false),
                ).clicked() {
                    clear = true;
                }
            }
        });

        if let Some(req) = load { self.open_new_tab(req); }
        if clear { self.state.history.clear(); store::save(&self.state); }
    }

    // ── Environments panel ───────────────────────────────────────────────────

    fn draw_environments_panel(&mut self, ui: &mut Ui) {
        ui.colored_label(TEXT_MID, RichText::new("Environments").size(13.0).strong());
        ui.add_space(6.0);

        let names: Vec<String> = self.state.environments.iter().map(|e| e.name.clone()).collect();
        for (i, name) in names.iter().enumerate() {
            let active = i == self.state.active_env;
            let fill = if active { PRIMARY_CONT } else { Color32::TRANSPARENT };
            let col  = if active { ON_PRIM_CONT } else { TEXT_MID };
            if ui.add(
                egui::Button::new(RichText::new(name.as_str()).color(col).size(13.0))
                    .fill(fill).stroke(Stroke::NONE).corner_radius(SHAPE_MEDIUM)
                    .min_size(Vec2::new(f32::INFINITY, 28.0)),
            ).clicked() {
                self.state.active_env = i;
            }
        }

        ui.add_space(6.0);
        if ui.add(
            egui::Button::new(RichText::new("Edit Environments").color(TEXT_DIM).size(12.0))
                .fill(Color32::TRANSPARENT).frame(false),
        ).clicked() {
            self.env_editor_open = true;
        }
    }

    // ── Main content area ────────────────────────────────────────────────────

    fn draw_main(&mut self, ui: &mut Ui, ctx: &egui::Context, palette: &ThemePalette) {
        if self.tabs.is_empty() { return; }
        let idx = self.active_tab;
        let protocol = self.tabs[idx].request.protocol.clone();

        match self.response_layout {
            ResponseLayout::Stacked => {
                egui::TopBottomPanel::top("req_panel")
                    .frame(Frame::none())
                    .resizable(true)
                    .default_height(300.0)
                    .min_height(180.0)
                    .show_inside(ui, |ui| {
                        egui::ScrollArea::vertical().id_salt("req_scroll").show(ui, |ui| {
                            match protocol {
                                Protocol::Rest => self.draw_rest_editor(ui, ctx, palette),
                                Protocol::Grpc => self.draw_grpc_editor(ui, ctx, palette),
                            }
                        });
                    });
                egui::CentralPanel::default()
                    .frame(Frame::none())
                    .show_inside(ui, |ui| {
                        match self.tabs[self.active_tab].request.protocol {
                            Protocol::Rest => self.draw_rest_response(ui, ctx),
                            Protocol::Grpc => self.draw_grpc_response(ui, ctx),
                        }
                    });
            }
            ResponseLayout::SideBySide => {
                egui::SidePanel::left("req_side")
                    .frame(Frame::none())
                    .default_width(ui.available_width() / 2.0)
                    .show_inside(ui, |ui| {
                        egui::ScrollArea::vertical().id_salt("req_scroll_h").show(ui, |ui| {
                            match protocol {
                                Protocol::Rest => self.draw_rest_editor(ui, ctx, palette),
                                Protocol::Grpc => self.draw_grpc_editor(ui, ctx, palette),
                            }
                        });
                    });
                egui::CentralPanel::default()
                    .frame(Frame::none())
                    .show_inside(ui, |ui| {
                        match self.tabs[self.active_tab].request.protocol {
                            Protocol::Rest => self.draw_rest_response(ui, ctx),
                            Protocol::Grpc => self.draw_grpc_response(ui, ctx),
                        }
                    });
            }
        }
    }

    // ── REST editor ──────────────────────────────────────────────────────────

    fn draw_rest_editor(&mut self, ui: &mut Ui, ctx: &egui::Context, palette: &ThemePalette) {
        let idx = self.active_tab;

        // URL bar
        ui.horizontal(|ui| {
            // Method dropdown — colored pill matching method color
            let mc = method_color(&self.tabs[idx].request.method);
            let mc_bg = Color32::from_rgba_unmultiplied(mc.r(), mc.g(), mc.b(), 30);
            let mc_hov = Color32::from_rgba_unmultiplied(mc.r(), mc.g(), mc.b(), 50);
            let prev_inactive = ui.visuals().widgets.inactive;
            let prev_hovered  = ui.visuals().widgets.hovered;
            let prev_open     = ui.visuals().widgets.open;
            ui.visuals_mut().widgets.inactive.bg_fill        = mc_bg;
            ui.visuals_mut().widgets.inactive.weak_bg_fill   = mc_bg;
            ui.visuals_mut().widgets.inactive.corner_radius  = egui::CornerRadius::same(20);
            ui.visuals_mut().widgets.inactive.bg_stroke      = Stroke::NONE;
            ui.visuals_mut().widgets.hovered.bg_fill         = mc_hov;
            ui.visuals_mut().widgets.hovered.weak_bg_fill    = mc_hov;
            ui.visuals_mut().widgets.hovered.corner_radius   = egui::CornerRadius::same(20);
            ui.visuals_mut().widgets.hovered.bg_stroke       = Stroke::NONE;
            ui.visuals_mut().widgets.open.bg_fill            = mc_bg;
            ui.visuals_mut().widgets.open.weak_bg_fill       = mc_bg;
            ui.visuals_mut().widgets.open.corner_radius      = egui::CornerRadius::same(20);
            ui.visuals_mut().widgets.open.bg_stroke          = Stroke::NONE;
            egui::ComboBox::from_id_salt("method_cb")
                .selected_text(RichText::new(self.tabs[idx].request.method.as_str()).color(mc).strong().size(13.0))
                .width(80.0)
                .show_ui(ui, |ui| {
                    for m in Method::all() {
                        let c = method_color(m);
                        let cur = self.tabs[idx].request.method.clone();
                        if ui.selectable_label(
                            cur == *m,
                            RichText::new(m.as_str()).color(c).strong(),
                        ).clicked() {
                            self.tabs[idx].request.method = m.clone();
                            self.tabs[idx].dirty = true;
                        }
                    }
                });
            ui.visuals_mut().widgets.inactive = prev_inactive;
            ui.visuals_mut().widgets.hovered  = prev_hovered;
            ui.visuals_mut().widgets.open     = prev_open;

            // URL + Send
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let loading = self.tabs[idx].loading;
                let send_btn = egui::Button::new(
                    RichText::new(if loading { "…" } else { "Send" })
                        .color(Color32::WHITE)
                        .size(14.0)
                        .strong(),
                )
                .fill(palette.accent)
                .stroke(Stroke::NONE)
                .corner_radius(SHAPE_FULL)
                .min_size(Vec2::new(68.0, 32.0));

                if ui.add_enabled(!loading, send_btn).clicked() {
                    self.send_rest_request(ctx.clone());
                }

                Frame::none()
                    .fill(Color32::from_rgba_unmultiplied(255, 255, 255, 10))
                    .corner_radius(SHAPE_MEDIUM)
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.tabs[idx].request.url)
                                .hint_text("https://api.example.com/endpoint")
                                .text_color(ON_SURF)
                                .font(egui::FontId::monospace(12.0))
                                .frame(false)
                                .desired_width(f32::INFINITY),
                        );
                    });
            });
        });

        ui.add_space(6.0);

        // Request sub-tabs
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            let tabs = [
                (RequestTab::Params,  "Params"),
                (RequestTab::Headers, "Headers"),
                (RequestTab::Body,    "Body"),
                (RequestTab::Auth,    "Auth"),
            ];
            for (variant, label) in &tabs {
                draw_underline_tab(ui, &mut self.tabs[idx].request_tab, variant.clone(), label, palette);
            }
        });

        thin_separator(ui);

        let request_tab = self.tabs[idx].request_tab.clone();
        match request_tab {
            RequestTab::Params  => self.draw_kv_table(ui, "params"),
            RequestTab::Headers => self.draw_kv_table(ui, "headers"),
            RequestTab::Body    => self.draw_body_tab(ui),
            RequestTab::Auth    => self.draw_auth_tab(ui, palette),
        }
    }

    fn draw_kv_table(&mut self, ui: &mut Ui, which: &str) {
        let idx = self.active_tab;
        let pairs = if which == "params" {
            &mut self.tabs[idx].request.params
        } else {
            &mut self.tabs[idx].request.headers
        };
        let mut to_delete: Option<usize> = None;

        ui.horizontal(|ui| {
            ui.add_space(28.0);
            ui.colored_label(TEXT_DIM, RichText::new("KEY").size(10.0));
            ui.add_space(148.0);
            ui.colored_label(TEXT_DIM, RichText::new("VALUE").size(10.0));
        });

        for (i, kv) in pairs.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    ui.set_height(28.0);
                    let dot_col = if kv.enabled { PRIMARY } else { TEXT_DIM.gamma_multiply(0.5) };
                    let (toggle_resp, painter) = ui.allocate_painter(Vec2::new(20.0, 28.0), egui::Sense::click());
                    painter.circle_filled(toggle_resp.rect.center(), 4.0, dot_col);
                    if toggle_resp.clicked() { kv.enabled = !kv.enabled; }

                    ui.add(
                        egui::TextEdit::singleline(&mut kv.key)
                            .hint_text("Key")
                            .text_color(if kv.enabled { ON_SURF } else { TEXT_DIM })
                            .frame(false)
                            .desired_width(150.0),
                    );
                    ui.add_space(8.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut kv.value)
                            .hint_text("Value")
                            .text_color(if kv.enabled { ON_SURF } else { TEXT_DIM })
                            .frame(false)
                            .desired_width(f32::INFINITY),
                    );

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
        if ui.add(egui::Button::new(RichText::new("+ Add row").color(PRIMARY).size(12.0)).frame(false)).clicked() {
            pairs.push(KeyValue::new());
        }
    }

    fn draw_body_tab(&mut self, ui: &mut Ui) {
        let idx = self.active_tab;
        let is_none = matches!(self.tabs[idx].request.body, BodyKind::None);
        let is_json = matches!(self.tabs[idx].request.body, BodyKind::RawJson(_));
        let is_text = matches!(self.tabs[idx].request.body, BodyKind::RawText(_));
        let is_form = matches!(self.tabs[idx].request.body, BodyKind::FormUrlEncoded(_));

        ui.horizontal(|ui| {
            if body_type_btn(ui, "none", is_none).clicked() {
                self.tabs[idx].request.body = BodyKind::None;
                self.tabs[idx].body_error = None;
            }
            if body_type_btn(ui, "JSON", is_json).clicked() {
                let prev = body_text(&self.tabs[idx].request);
                self.tabs[idx].request.body = BodyKind::RawJson(prev);
            }
            if body_type_btn(ui, "text", is_text).clicked() {
                let prev = body_text(&self.tabs[idx].request);
                self.tabs[idx].request.body = BodyKind::RawText(prev);
            }
            if body_type_btn(ui, "form", is_form).clicked() {
                self.tabs[idx].request.body = BodyKind::FormUrlEncoded(vec![KeyValue::new()]);
            }

            if is_json {
                ui.add_space(8.0);
                if ui.add(
                    egui::Button::new(RichText::new("Prettify").color(TEXT_MID).size(11.5))
                        .fill(FILL2).corner_radius(SHAPE_FULL)
                        .min_size(Vec2::new(0.0, 24.0)),
                ).clicked() {
                    if let BodyKind::RawJson(text) = &self.tabs[idx].request.body {
                        match try_prettify_json(text) {
                            Some(pretty) => {
                                self.tabs[idx].request.body = BodyKind::RawJson(pretty);
                                self.tabs[idx].body_error = None;
                            }
                            None => {
                                self.tabs[idx].body_error = Some("Invalid JSON".to_string());
                            }
                        }
                    }
                }
            }
        });

        // Show JSON error if any
        if let Some(err) = &self.tabs[idx].body_error.clone() {
            ui.add_space(2.0);
            ui.colored_label(ERROR, RichText::new(format!("⚠ {err}")).size(11.5));
        }

        ui.add_space(4.0);

        // Draw body editor
        let idx = self.active_tab;
        match &self.tabs[idx].request.body {
            BodyKind::None => {
                ui.colored_label(TEXT_DIM, "No body.");
            }
            BodyKind::RawJson(_) | BodyKind::RawText(_) => {
                // Extract text as mutable ref
                let changed = {
                    if let BodyKind::RawJson(text) | BodyKind::RawText(text) = &mut self.tabs[idx].request.body {
                        egui::ScrollArea::vertical().max_height(140.0).id_salt("body_scroll").show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(text)
                                    .id(egui::Id::new("body_text_editor"))  // stable id prevents focus loss on each keypress
                                    .code_editor()
                                    .desired_rows(7)
                                    .text_color(TEXT_BRIGHT)
                                    .desired_width(f32::INFINITY),
                            ).changed()
                        }).inner
                    } else { false }
                };
                if changed {
                    if let BodyKind::RawJson(t) = &self.tabs[idx].request.body {
                        let txt = t.clone();
                        self.tabs[idx].body_error = if txt.trim().is_empty() || serde_json::from_str::<serde_json::Value>(&txt).is_ok() {
                            None
                        } else {
                            Some("Invalid JSON".to_string())
                        };
                    }
                }
            }
            BodyKind::FormUrlEncoded(_) => {
                let mut to_delete: Option<usize> = None;
                if let BodyKind::FormUrlEncoded(pairs) = &mut self.tabs[idx].request.body {
                    egui::Grid::new("body_form").num_columns(4).striped(true).show(ui, |ui| {
                        ui.colored_label(TEXT_DIM, "");
                        ui.colored_label(TEXT_DIM, RichText::new("KEY").size(10.0).strong());
                        ui.colored_label(TEXT_DIM, RichText::new("VALUE").size(10.0).strong());
                        ui.label(""); ui.end_row();
                        for (i, kv) in pairs.iter_mut().enumerate() {
                            ui.push_id(i, |ui| {
                                ui.checkbox(&mut kv.enabled, "");
                                ui.add(egui::TextEdit::singleline(&mut kv.key).hint_text("Key").desired_width(140.0));
                                ui.add(egui::TextEdit::singleline(&mut kv.value).hint_text("Value").desired_width(170.0));
                                if ui.small_button(RichText::new("×").color(TEXT_DIM)).clicked() { to_delete = Some(i); }
                            });
                            ui.end_row();
                        }
                    });
                    if let Some(i) = to_delete { pairs.remove(i); }
                }
                if ui.add(egui::Button::new(RichText::new("+ Add row").color(ORANGE).size(12.0)).frame(false)).clicked() {
                    if let BodyKind::FormUrlEncoded(pairs) = &mut self.tabs[idx].request.body {
                        pairs.push(KeyValue::new());
                    }
                }
            }
        }
    }

    fn draw_auth_tab(&mut self, ui: &mut Ui, palette: &ThemePalette) {
        let idx = self.active_tab;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (variant, label) in [
                (AuthKind::None,        "No Auth"),
                (AuthKind::Bearer,      "Bearer"),
                (AuthKind::Basic,       "Basic"),
                (AuthKind::ApiKeyHeader,"API Key"),
            ] {
                let active = self.tabs[idx].auth_kind == variant;
                if body_type_btn(ui, label, active).clicked() {
                    self.tabs[idx].auth_kind = variant;
                }
            }
        });

        ui.add_space(6.0);

        match self.tabs[idx].auth_kind.clone() {
            AuthKind::None => { ui.colored_label(TEXT_DIM, "No authentication."); }
            AuthKind::Bearer => {
                ui.horizontal(|ui| {
                    ui.colored_label(TEXT_DIM, "Token:");
                    ui.add(egui::TextEdit::singleline(&mut self.tabs[idx].bearer_token).desired_width(f32::INFINITY));
                });
            }
            AuthKind::Basic => {
                egui::Grid::new("auth_basic").num_columns(2).show(ui, |ui| {
                    ui.colored_label(TEXT_DIM, "Username"); ui.text_edit_singleline(&mut self.tabs[idx].basic_user); ui.end_row();
                    ui.colored_label(TEXT_DIM, "Password");
                    ui.add(egui::TextEdit::singleline(&mut self.tabs[idx].basic_pass).password(true)); ui.end_row();
                });
            }
            AuthKind::ApiKeyHeader | AuthKind::ApiKeyQuery => {
                egui::Grid::new("auth_key").num_columns(2).show(ui, |ui| {
                    ui.colored_label(TEXT_DIM, "Key");   ui.text_edit_singleline(&mut self.tabs[idx].apikey_key); ui.end_row();
                    ui.colored_label(TEXT_DIM, "Value"); ui.text_edit_singleline(&mut self.tabs[idx].apikey_val); ui.end_row();
                    ui.colored_label(TEXT_DIM, "In");
                    ui.horizontal(|ui| {
                        if ui.selectable_label(self.tabs[idx].apikey_in_header, "Header").clicked() {
                            self.tabs[idx].apikey_in_header = true;
                            self.tabs[idx].auth_kind = AuthKind::ApiKeyHeader;
                        }
                        if ui.selectable_label(!self.tabs[idx].apikey_in_header, "Query").clicked() {
                            self.tabs[idx].apikey_in_header = false;
                            self.tabs[idx].auth_kind = AuthKind::ApiKeyQuery;
                        }
                    });
                    ui.end_row();
                });
            }
        }

        // Sync auth UI back to request.auth
        let tab = &mut self.tabs[idx];
        tab.request.auth = match tab.auth_kind.clone() {
            AuthKind::None => Auth::None,
            AuthKind::Bearer => Auth::Bearer(tab.bearer_token.clone()),
            AuthKind::Basic => Auth::Basic { username: tab.basic_user.clone(), password: tab.basic_pass.clone() },
            AuthKind::ApiKeyHeader => Auth::ApiKey { key: tab.apikey_key.clone(), value: tab.apikey_val.clone(), in_header: true },
            AuthKind::ApiKeyQuery => Auth::ApiKey { key: tab.apikey_key.clone(), value: tab.apikey_val.clone(), in_header: false },
        };
    }

    // ── REST response ────────────────────────────────────────────────────────

    fn draw_rest_response(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let idx = self.active_tab;

        if self.tabs[idx].loading {
            ui.horizontal(|ui| { ui.spinner(); ui.colored_label(TEXT_DIM, "Waiting for response…"); });
            return;
        }

        if let Some(err) = &self.tabs[idx].error.clone() {
            Frame::none()
                .fill(ERROR.gamma_multiply(0.12))
                .corner_radius(SHAPE_MEDIUM)
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.colored_label(ERROR, "x");
                        ui.add_space(6.0);
                        ui.colored_label(ERROR, err.as_str());
                    });
                });
            return;
        }

        let Some(resp) = &self.tabs[idx].response else {
            ui.add_space(48.0);
            ui.vertical_centered(|ui| {
                ui.colored_label(TEXT_DIM, RichText::new("Enter a URL and press Send").size(14.0));
            });
            return;
        };

        // Extract display info before borrowing tabs[idx] mutably
        let (body_clone, size_bytes, elapsed_ms, status, status_text) = {
            let r = resp;
            (r.body.clone(), r.size_bytes, r.elapsed_ms, r.status, r.status_text.clone())
        };

        // Status bar
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            draw_underline_tab_simple(ui, &mut self.tabs[idx].response_tab, ResponseTab::Body, "Pretty");
            draw_underline_tab_simple(ui, &mut self.tabs[idx].response_tab, ResponseTab::Raw, "Raw");
            draw_underline_tab_simple(ui, &mut self.tabs[idx].response_tab, ResponseTab::Headers, "Headers");

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if ui.add(
                    egui::Button::new(RichText::new("⎘ Copy").color(SECONDARY).size(12.0))
                        .fill(SEC_CONT).stroke(Stroke::NONE).corner_radius(SHAPE_FULL)
                        .min_size(Vec2::new(64.0, 24.0)),
                ).clicked() {
                    ctx.copy_text(body_clone.clone());
                }
                stat_chip(ui, format_size(size_bytes), SURF_HIGHEST);
                stat_chip(ui, format!("{elapsed_ms}ms"), SURF_HIGHEST);
                let sc = status_color(status);
                Frame::none()
                    .fill(sc.gamma_multiply(0.18))
                    .corner_radius(SHAPE_FULL)
                    .inner_margin(Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.colored_label(sc, RichText::new(format!("{status} {status_text}")).strong().size(12.5));
                    });
            });
        });

        thin_separator(ui);

        let resp = self.tabs[idx].response.as_ref().unwrap();
        match self.tabs[idx].response_tab.clone() {
            ResponseTab::Raw => {
                egui::ScrollArea::vertical().id_salt("resp_raw").show(ui, |ui| {
                    Frame::none().fill(SURF).corner_radius(SHAPE_MEDIUM).inner_margin(Margin::same(12))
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
                        draw_highlighted_json(ui, &resp.body);
                    } else {
                        Frame::none().fill(SURF).corner_radius(SHAPE_MEDIUM).inner_margin(Margin::same(12))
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

    // ── gRPC editor ──────────────────────────────────────────────────────────

    fn draw_grpc_editor(&mut self, ui: &mut Ui, ctx: &egui::Context, palette: &ThemePalette) {
        let idx = self.active_tab;

        // gRPC host bar
        ui.horizontal(|ui| {
            // Host field
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Invoke button
                let loading = self.tabs[idx].grpc_loading;
                if ui.add_enabled(
                    !loading,
                    egui::Button::new(RichText::new(if loading { "…" } else { "Invoke" }).color(Color32::WHITE).size(14.0).strong())
                        .fill(palette.accent).stroke(Stroke::NONE)
                        .corner_radius(SHAPE_FULL).min_size(Vec2::new(70.0, 32.0)),
                ).clicked() {
                    self.send_grpc_request(ctx.clone());
                }

                Frame::none().fill(FILL).corner_radius(SHAPE_MEDIUM).inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.tabs[idx].request.grpc.host)
                                .hint_text("localhost:50051")
                                .text_color(ON_SURF).frame(false).desired_width(f32::INFINITY),
                        );
                    });
            });
        });

        ui.add_space(6.0);

        // Service / Method selector row
        ui.horizontal(|ui| {
            // Reflect button
            let reflecting = self.tabs[idx].grpc_reflecting;
            if ui.add_enabled(
                !reflecting,
                egui::Button::new(RichText::new(if reflecting { "…" } else { "Reflect" }).size(12.0).color(TEXT_MID))
                    .fill(FILL2).corner_radius(SHAPE_FULL).min_size(Vec2::new(0.0, 26.0)),
            ).clicked() {
                let addr = self.tabs[idx].request.grpc.host.clone();
                let (tx, rx) = mpsc::channel();
                self.tabs[idx].grpc_reflect_rx = Some(rx);
                self.tabs[idx].grpc_reflecting = true;
                self.tabs[idx].grpc_error = None;
                self.grpc_client.reflect(addr, tx);
            }

            // Import proto button
            let importing = self.tabs[idx].grpc_importing;
            if ui.add_enabled(
                !importing,
                egui::Button::new(RichText::new("Import .proto").size(12.0).color(TEXT_MID))
                    .fill(FILL2).corner_radius(SHAPE_FULL).min_size(Vec2::new(0.0, 26.0)),
            ).clicked() {
                // Open file dialog on main thread
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Protocol Buffer", &["proto"])
                    .pick_file()
                {
                    if let Ok(proto_text) = std::fs::read_to_string(&path) {
                        let (tx, rx) = mpsc::channel();
                        self.tabs[idx].grpc_import_rx = Some(rx);
                        self.tabs[idx].grpc_importing = true;
                        self.tabs[idx].grpc_error = None;
                        self.grpc_client.import_proto(proto_text, tx);
                    }
                }
            }

            // Service dropdown (from reflected/imported services)
            let svc_names: Vec<String> = self.tabs[idx].grpc_services.iter().map(|s| s.name.clone()).collect();
            if !svc_names.is_empty() {
                let sel = self.tabs[idx].grpc_service_sel.min(svc_names.len().saturating_sub(1));
                egui::ComboBox::from_id_salt("grpc_svc")
                    .selected_text(svc_names.get(sel).map(|s| s.as_str()).unwrap_or(""))
                    .width(200.0)
                    .show_ui(ui, |ui| {
                        for (i, name) in svc_names.iter().enumerate() {
                            if ui.selectable_label(i == sel, name).clicked() {
                                let (mname, msample) = self.tabs[idx].grpc_services.get(i)
                                    .and_then(|s| s.methods.first())
                                    .map(|m| (m.name.clone(), m.sample_json.clone()))
                                    .unwrap_or_default();
                                self.tabs[idx].grpc_service_sel = i;
                                self.tabs[idx].grpc_method_sel = 0;
                                self.tabs[idx].request.grpc.service = name.clone();
                                self.tabs[idx].request.grpc.method = mname;
                                self.tabs[idx].request.grpc.message = msample;
                            }
                        }
                    });

                // Method dropdown
                let svc_idx = self.tabs[idx].grpc_service_sel;
                let method_names: Vec<String> = self.tabs[idx].grpc_services.get(svc_idx)
                    .map(|s| s.methods.iter().map(|m| m.name.clone()).collect())
                    .unwrap_or_default();

                if !method_names.is_empty() {
                    let msel = self.tabs[idx].grpc_method_sel.min(method_names.len().saturating_sub(1));
                    egui::ComboBox::from_id_salt("grpc_method")
                        .selected_text(method_names.get(msel).map(|s| s.as_str()).unwrap_or(""))
                        .width(180.0)
                        .show_ui(ui, |ui| {
                            for (i, name) in method_names.iter().enumerate() {
                                if ui.selectable_label(i == msel, name).clicked() {
                                    let sample = self.tabs[idx].grpc_services.get(svc_idx)
                                        .and_then(|s| s.methods.get(i))
                                        .map(|m| m.sample_json.clone())
                                        .unwrap_or_default();
                                    self.tabs[idx].grpc_method_sel = i;
                                    self.tabs[idx].request.grpc.method = name.clone();
                                    self.tabs[idx].request.grpc.message = sample;
                                }
                            }
                        });
                }
            } else {
                // Manual service/method entry
                ui.colored_label(TEXT_DIM, RichText::new("No schema — enter manually").size(11.5));
            }
        });

        // Show services count or loading state
        if self.tabs[idx].grpc_reflecting || self.tabs[idx].grpc_importing {
            ui.horizontal(|ui| { ui.spinner(); ui.colored_label(TEXT_DIM, "Loading schema…"); });
        } else if !self.tabs[idx].grpc_services.is_empty() {
            ui.colored_label(TEXT_DIM, RichText::new(format!("{} service(s) loaded", self.tabs[idx].grpc_services.len())).size(11.0));
        }

        ui.add_space(6.0);

        // Manual service/method entry fields (always shown)
        egui::Grid::new("grpc_manual").num_columns(2).show(ui, |ui| {
            ui.colored_label(TEXT_DIM, "Service");
            ui.add(egui::TextEdit::singleline(&mut self.tabs[idx].request.grpc.service)
                .hint_text("pkg.ServiceName").desired_width(f32::INFINITY));
            ui.end_row();
            ui.colored_label(TEXT_DIM, "Method");
            ui.add(egui::TextEdit::singleline(&mut self.tabs[idx].request.grpc.method)
                .hint_text("MethodName").desired_width(f32::INFINITY));
            ui.end_row();
        });

        ui.add_space(6.0);

        // Message / Metadata tabs
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            for (variant, label) in [(GrpcEditorTab::Message, "Message"), (GrpcEditorTab::Metadata, "Metadata")] {
                let active = self.tabs[idx].grpc_tab == variant;
                let r = ui.add(
                    egui::Button::new(RichText::new(label).color(if active { palette.accent } else { TEXT_MID }).size(12.5))
                        .fill(Color32::TRANSPARENT).frame(false).min_size(Vec2::new(0.0, 28.0)),
                );
                if r.clicked() { self.tabs[idx].grpc_tab = variant.clone(); }
                if active {
                    ui.painter().line_segment(
                        [Pos2::new(r.rect.left() + 4.0, r.rect.bottom()), Pos2::new(r.rect.right() - 4.0, r.rect.bottom())],
                        Stroke::new(2.0, palette.accent),
                    );
                }
            }
        });

        thin_separator(ui);

        let grpc_tab = self.tabs[idx].grpc_tab.clone();
        match grpc_tab {
            GrpcEditorTab::Message => {
                egui::ScrollArea::vertical().max_height(140.0).id_salt("grpc_msg_scroll").show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.tabs[idx].request.grpc.message)
                            .code_editor().desired_rows(7).text_color(TEXT_BRIGHT).desired_width(f32::INFINITY),
                    );
                });
            }
            GrpcEditorTab::Metadata => {
                let pairs = &mut self.tabs[idx].request.grpc.metadata;
                let mut to_delete: Option<usize> = None;
                egui::Grid::new("grpc_meta").num_columns(3).striped(true).show(ui, |ui| {
                    for (i, kv) in pairs.iter_mut().enumerate() {
                        ui.push_id(i, |ui| {
                            ui.add(egui::TextEdit::singleline(&mut kv.key).hint_text("Key").desired_width(130.0));
                            ui.add(egui::TextEdit::singleline(&mut kv.value).hint_text("Value").desired_width(160.0));
                            if ui.small_button(RichText::new("✕").color(TEXT_DIM)).clicked() { to_delete = Some(i); }
                        });
                        ui.end_row();
                    }
                });
                if let Some(i) = to_delete { self.tabs[idx].request.grpc.metadata.remove(i); }
                if ui.add(egui::Button::new(RichText::new("+ Add").color(PRIMARY).size(12.0)).frame(false)).clicked() {
                    self.tabs[idx].request.grpc.metadata.push(KeyValue::new());
                }
            }
        }
    }

    // ── gRPC response ────────────────────────────────────────────────────────

    fn draw_grpc_response(&mut self, ui: &mut Ui, _ctx: &egui::Context) {
        let idx = self.active_tab;

        if self.tabs[idx].grpc_loading {
            ui.horizontal(|ui| { ui.spinner(); ui.colored_label(TEXT_DIM, "Invoking…"); });
            return;
        }

        if let Some(err) = &self.tabs[idx].grpc_error.clone() {
            Frame::none()
                .fill(ERROR.gamma_multiply(0.12))
                .corner_radius(SHAPE_MEDIUM)
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.colored_label(ERROR, err.as_str());
                });
        }

        if let Some(resp) = &self.tabs[idx].grpc_response.clone() {
            egui::ScrollArea::vertical().id_salt("grpc_resp_scroll").show(ui, |ui| {
                draw_highlighted_json(ui, resp);
            });
        } else if self.tabs[idx].grpc_error.is_none() {
            ui.add_space(48.0);
            ui.vertical_centered(|ui| {
                ui.colored_label(TEXT_DIM, RichText::new("Fill in host/service/method and press Invoke").size(14.0));
            });
        }
    }

    // ── Send requests ────────────────────────────────────────────────────────

    fn send_rest_request(&mut self, ctx: egui::Context) {
        let idx = self.active_tab;
        // Auth is kept in sync in draw_auth_tab; build it now for the send
        let tab = &mut self.tabs[idx];
        tab.loading = true;
        tab.response = None;
        tab.error = None;
        let spec = tab.request.clone();
        let env = self.state.environments.get(self.state.active_env)
            .cloned()
            .unwrap_or_default();
        let (tx, rx): (Sender<Result<ResponseData, String>>, _) = mpsc::channel();
        tab.rx = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(http::execute(&spec, &env));
            ctx.request_repaint();
        });
    }

    fn send_grpc_request(&mut self, ctx: egui::Context) {
        let idx = self.active_tab;
        let tab = &mut self.tabs[idx];
        tab.grpc_loading = true;
        tab.grpc_response = None;
        tab.grpc_error = None;
        let addr = tab.request.grpc.host.clone();
        let service = tab.request.grpc.service.clone();
        let method = tab.request.grpc.method.clone();
        let message = tab.request.grpc.message.clone();
        let (tx, rx) = mpsc::channel();
        tab.grpc_rx = Some(rx);
        self.grpc_client.call(addr, service, method, message, tx);
        ctx.request_repaint();
    }

    // ── Settings window ──────────────────────────────────────────────────────

    fn draw_settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings { return; }
        egui::Window::new("Settings")
            .collapsible(false)
            .resizable(false)
            .default_width(360.0)
            .show(ctx, |ui| {
                ui.colored_label(ON_SURF_VAR, RichText::new("THEME").size(11.0).strong());
                ui.add_space(8.0);

                let themes = [
                    (Theme::NavyOrange,    "Navy + Orange",   Color32::from_rgb(255, 149,  0),  Color32::from_rgb(14, 16, 26)),
                    (Theme::SlateBlue,     "Slate + Blue",    Color32::from_rgb( 60, 150, 255), Color32::from_rgb(14, 18, 30)),
                    (Theme::BlackAmber,    "Black + Amber",   Color32::from_rgb(217, 119,   6), Color32::from_rgb( 8,  6,  4)),
                    (Theme::EspressoPurple,"Espresso + Purple",Color32::from_rgb(155, 48, 255), Color32::from_rgb(18, 12, 20)),
                ];

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for (theme, label, accent, bg) in &themes {
                        let active = self.theme == *theme;
                        let resp = ui.add(
                            egui::Button::new("")
                                .fill(*bg)
                                .stroke(if active {
                                    Stroke::new(2.5, *accent)
                                } else {
                                    Stroke::new(1.0, OUTLINE)
                                })
                                .corner_radius(SHAPE_MEDIUM)
                                .min_size(Vec2::new(70.0, 42.0)),
                        );
                        // Draw accent swatch inside
                        let r = resp.rect;
                        ui.painter().rect_filled(
                            egui::Rect::from_min_max(
                                Pos2::new(r.left() + 6.0, r.bottom() - 10.0),
                                Pos2::new(r.right() - 6.0, r.bottom() - 4.0),
                            ),
                            2u8, *accent,
                        );
                        ui.painter().text(
                            Pos2::new(r.center().x, r.top() + 14.0),
                            egui::Align2::CENTER_CENTER,
                            *label,
                            FontId::proportional(10.0),
                            if active { ON_SURF } else { TEXT_DIM },
                        );
                        if resp.clicked() {
                            self.theme = theme.clone();
                        }
                    }
                });

                ui.add_space(16.0);
                ui.colored_label(ON_SURF_VAR, RichText::new("RESPONSE LAYOUT").size(11.0).strong());
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    let is_stacked = self.response_layout == ResponseLayout::Stacked;
                    if ui.add(
                        egui::Button::new(RichText::new("Stacked").size(13.0).color(if is_stacked { ON_SURF } else { TEXT_DIM }))
                            .fill(if is_stacked { FILL } else { Color32::TRANSPARENT })
                            .corner_radius(SHAPE_MEDIUM)
                            .min_size(Vec2::new(100.0, 36.0)),
                    ).clicked() {
                        self.response_layout = ResponseLayout::Stacked;
                    }
                    if ui.add(
                        egui::Button::new(RichText::new("Side by Side").size(13.0).color(if !is_stacked { ON_SURF } else { TEXT_DIM }))
                            .fill(if !is_stacked { FILL } else { Color32::TRANSPARENT })
                            .corner_radius(SHAPE_MEDIUM)
                            .min_size(Vec2::new(100.0, 36.0)),
                    ).clicked() {
                        self.response_layout = ResponseLayout::SideBySide;
                    }
                });

                ui.add_space(12.0);
                if ui.button("Close").clicked() { self.show_settings = false; }
            });
    }

    // ── Environment editor ───────────────────────────────────────────────────

    fn draw_env_editor(&mut self, ctx: &egui::Context) {
        if !self.env_editor_open { return; }
        egui::Window::new("Environment & Save")
            .collapsible(false)
            .resizable(true)
            .default_width(400.0)
            .show(ctx, |ui| {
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
                                if ui.small_button("×").clicked() { to_del = Some(k.clone()); }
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
                    let coll_names: Vec<_> = self.state.collections.iter().map(|c| c.name.clone()).collect();
                    egui::ComboBox::from_id_salt("save_col_cb")
                        .selected_text(self.save_to_collection.and_then(|i| coll_names.get(i)).map(|n| n.as_str()).unwrap_or("— select —"))
                        .show_ui(ui, |ui| {
                            for (i, name) in coll_names.iter().enumerate() {
                                ui.selectable_value(&mut self.save_to_collection, Some(i), name);
                            }
                        });
                    ui.add(egui::TextEdit::singleline(&mut self.new_request_name).hint_text("Name").desired_width(100.0));
                    if ui.add_enabled(self.save_to_collection.is_some(), egui::Button::new("Save").fill(PRIMARY).corner_radius(SHAPE_FULL)).clicked() {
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

                // Update badge
                if let Some(ref ver) = self.update_available.clone() {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.colored_label(ON_SURF, format!("{ver} available —"));
                        if ui.link("Download").clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab("https://github.com/jithintm/rustman/releases/latest"));
                        }
                    });
                }
            });
    }

    // ── Codegen window ───────────────────────────────────────────────────────

    fn regenerate_code(&mut self) {
        let env = self.active_env().clone();
        let req = &self.tabs[self.active_tab].request;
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
                        if ui.button("Copy").clicked() { ctx.copy_text(self.codegen_output.clone()); }
                    });
                });
                ui.separator();
                egui::ScrollArea::both().id_salt("codegen_scroll").show(ui, |ui| {
                    Frame::none().fill(FILL2).corner_radius(4u8).inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.add(egui::TextEdit::multiline(&mut self.codegen_output.as_str())
                                .code_editor().desired_width(f32::INFINITY)
                                .text_color(TEXT_BRIGHT).desired_rows(18));
                        });
                });
                ui.add_space(4.0);
                if ui.button("Close").clicked() { self.codegen_open = false; }
            });
    }

    // ── Import window ────────────────────────────────────────────────────────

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
                    if ui.selectable_label(is_curl, RichText::new("cURL").color(if is_curl { ORANGE } else { TEXT_DIM })).clicked() {
                        self.import_kind = ImportKind::Curl;
                    }
                    if ui.selectable_label(is_postman, RichText::new("Postman Collection").color(if is_postman { ORANGE } else { TEXT_DIM })).clicked() {
                        self.import_kind = ImportKind::PostmanCollection;
                    }
                });

                ui.add_space(8.0);
                let hint = match self.import_kind {
                    ImportKind::Curl => "Paste a curl command…",
                    ImportKind::PostmanCollection => "Paste Postman Collection v2.1 JSON…",
                };

                Frame::none().fill(FILL2).corner_radius(SHAPE_MEDIUM).inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical().max_height(200.0).id_salt("import_scroll").show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut self.import_text)
                                    .hint_text(hint)
                                    .code_editor().desired_rows(9)
                                    .desired_width(f32::INFINITY)
                                    .text_color(ON_SURF).frame(false),
                            );
                        });
                    });

                if let Some(err) = &self.import_error {
                    ui.add_space(4.0);
                    ui.colored_label(ERROR, err.as_str());
                }

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let can = !self.import_text.trim().is_empty();
                    if ui.add_enabled(can,
                        egui::Button::new(RichText::new("Import").color(Color32::WHITE).size(13.0).strong())
                            .fill(BLUE_SEND).stroke(Stroke::NONE).corner_radius(SHAPE_FULL)
                            .min_size(Vec2::new(80.0, 28.0)),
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
                    if ui.add(
                        egui::Button::new(RichText::new("Cancel").color(ON_SURF).size(13.0))
                            .fill(FILL2).stroke(Stroke::NONE).corner_radius(SHAPE_FULL)
                            .min_size(Vec2::new(80.0, 28.0)),
                    ).clicked() {
                        self.import_open = false; self.import_text.clear(); self.import_error = None;
                    }
                });
            });
    }
}

// ── eframe::App impl ─────────────────────────────────────────────────────────

impl eframe::App for RustmanApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Poll all channels
        self.poll_channels();

        // Poll update checker
        if self.update_available.is_none() {
            if let Some(ref rx) = self.update_rx {
                if let Ok(ver) = rx.try_recv() {
                    self.update_available = Some(ver);
                }
            }
        }

        let palette = theme_palette(&self.theme);

        // ── Tab bar ──────────────────────────────────────────────────────────
        egui::TopBottomPanel::top("tabbar")
            .exact_height(38.0)
            .frame(Frame::none().fill(palette.tab_bar_bg).inner_margin(Margin { left: 0, right: 0, top: 4, bottom: 4 }))
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(2.0, 0.0);
                self.draw_tabbar(ui, &palette);
            });

        // ── Icon rail ────────────────────────────────────────────────────────
        egui::SidePanel::left("icon_rail")
            .exact_width(50.0)
            .frame(Frame::none().fill(palette.sidebar_bg).inner_margin(Margin::same(7)))
            .show_separator_line(false)
            .show(ctx, |ui| {
                self.draw_icon_rail(ui, &palette);
            });

        // ── Collection / History / Env panel ─────────────────────────────────
        egui::SidePanel::left("list_panel")
            .default_width(230.0)
            .min_width(160.0)
            .frame(Frame::none().fill(palette.panel_bg).inner_margin(Margin { left: 12, right: 12, top: 12, bottom: 12 }))
            .show_separator_line(true)
            .show(ctx, |ui| {
                // Footer: env pill at bottom (like mockup)
                egui::TopBottomPanel::bottom("sidebar_footer")
                    .frame(Frame::none().inner_margin(Margin { left: 0, right: 0, top: 8, bottom: 0 }))
                    .show_separator_line(false)
                    .show_inside(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (dot, _) = ui.allocate_exact_size(Vec2::splat(7.0), egui::Sense::hover());
                            ui.painter().circle_filled(dot.center(), 3.0, Color32::from_rgb(48, 209, 88));
                            ui.add_space(3.0);
                            let env_names: Vec<String> = self.state.environments.iter().map(|e| e.name.clone()).collect();
                            let env_label = env_names.get(self.state.active_env).cloned().unwrap_or_else(|| "No Environment".into());
                            egui::ComboBox::from_id_salt("sidebar_env")
                                .selected_text(RichText::new(&env_label).color(TEXT_MID).size(11.0))
                                .width(120.0)
                                .show_ui(ui, |ui| {
                                    for (i, name) in env_names.iter().enumerate() {
                                        ui.selectable_value(&mut self.state.active_env, i, name);
                                    }
                                    ui.separator();
                                    if ui.selectable_label(false, "+ Edit environments").clicked() {
                                        self.env_editor_open = true;
                                    }
                                });
                        });
                    });

                egui::ScrollArea::vertical().show(ui, |ui| {
                    match self.sidebar_section.clone() {
                        SidebarSection::Collections => self.draw_collection_tree(ui, &palette),
                        SidebarSection::History => self.draw_history_panel(ui),
                        SidebarSection::Environments => self.draw_environments_panel(ui),
                    }
                });
            });

        // ── Overlay windows ──────────────────────────────────────────────────
        self.draw_settings_window(ctx);
        self.draw_env_editor(ctx);
        self.draw_codegen_window(ctx);
        self.draw_import_window(ctx);

        // ── Main content ─────────────────────────────────────────────────────
        egui::CentralPanel::default()
            .frame(Frame::none().fill(BG).inner_margin(Margin { left: 16, right: 16, top: 12, bottom: 12 }))
            .show(ctx, |ui| {
                self.draw_main(ui, ctx, &palette);
            });
    }
}

// ── JSON syntax highlighting ─────────────────────────────────────────────────

fn draw_highlighted_json(ui: &mut Ui, json: &str) {
    let mono = FontId::monospace(12.5);
    let lnum_font = FontId::monospace(11.0);

    Frame::none()
        .fill(SURF)
        .corner_radius(SHAPE_MEDIUM)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            egui::ScrollArea::horizontal().show(ui, |ui| {
                let lines: Vec<&str> = json.lines().collect();
                let total = lines.len();
                let gutter_width = if total < 10 { 20.0 } else if total < 100 { 28.0 } else { 36.0 };

                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(gutter_width);
                        for n in 1..=total {
                            ui.add(
                                egui::Label::new(LayoutJob::single_section(
                                    format!("{n}"),
                                    TextFormat { font_id: lnum_font.clone(), color: JSON_LNUM, ..Default::default() },
                                )).wrap_mode(egui::TextWrapMode::Extend),
                            );
                        }
                    });
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        let job = build_json_highlight_job(json, &mono);
                        ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Extend));
                    });
                });
            });
        });
}

fn build_json_highlight_job(json: &str, font: &FontId) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut chars = json.chars().peekable();
    let mut in_string = false;
    let mut is_key = true;
    let mut escape = false;
    let mut buf = String::new();
    let mut after_colon = false;

    fn push(job: &mut LayoutJob, text: &str, color: Color32, font: &FontId) {
        if text.is_empty() { return; }
        job.append(text, 0.0, TextFormat { font_id: font.clone(), color, ..Default::default() });
    }

    while let Some(c) = chars.next() {
        if escape { buf.push(c); escape = false; continue; }
        if in_string {
            if c == '\\' { buf.push(c); escape = true; }
            else if c == '"' {
                buf.push('"');
                push(&mut job, &buf, if is_key { JSON_KEY } else { JSON_STR }, font);
                buf.clear();
                in_string = false;
                if is_key { is_key = false; }
            } else { buf.push(c); }
        } else {
            match c {
                '"' => {
                    push(&mut job, &buf, JSON_PUNCT, font); buf.clear();
                    buf.push('"');
                    in_string = true;
                    is_key = !after_colon;
                    if after_colon { after_colon = false; }
                }
                ':' => {
                    push(&mut job, &buf, JSON_PUNCT, font); buf.clear();
                    push(&mut job, ":", JSON_PUNCT, font);
                    after_colon = true; is_key = false;
                }
                ',' => {
                    push(&mut job, &buf, JSON_PUNCT, font); buf.clear();
                    push(&mut job, ",", JSON_PUNCT, font);
                    after_colon = false; is_key = true;
                }
                '{' | '}' | '[' | ']' => {
                    let trimmed = buf.trim();
                    if !trimmed.is_empty() { push(&mut job, trimmed, keyword_color(trimmed), font); }
                    else { push(&mut job, &buf, JSON_PUNCT, font); }
                    buf.clear();
                    if c == '{' || c == '[' { is_key = true; after_colon = false; }
                    push(&mut job, &c.to_string(), JSON_PUNCT, font);
                }
                '\n' => {
                    let trimmed = buf.trim();
                    if !trimmed.is_empty() { push(&mut job, trimmed, keyword_color(trimmed), font); }
                    else if !buf.is_empty() { push(&mut job, &buf, JSON_PUNCT, font); }
                    buf.clear();
                    push(&mut job, "\n", JSON_PUNCT, font);
                }
                _ => { buf.push(c); }
            }
        }
    }
    if !buf.is_empty() {
        let trimmed = buf.trim();
        push(&mut job, &buf, if trimmed.is_empty() { JSON_PUNCT } else { keyword_color(trimmed) }, font);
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

// ── Small helpers ────────────────────────────────────────────────────────────

fn draw_underline_tab<T: PartialEq + Clone>(
    ui: &mut Ui,
    current: &mut T,
    variant: T,
    label: &str,
    palette: &ThemePalette,
) {
    let active = *current == variant;
    let txt = if active {
        RichText::new(label).color(palette.accent).size(13.0).strong()
    } else {
        RichText::new(label).color(TEXT_MID).size(13.0)
    };
    let r = ui.add(egui::Button::new(txt).fill(Color32::TRANSPARENT).frame(false).min_size(Vec2::new(0.0, 32.0)));
    if r.clicked() { *current = variant; }
    if active {
        ui.painter().line_segment(
            [Pos2::new(r.rect.left() + 4.0, r.rect.bottom()), Pos2::new(r.rect.right() - 4.0, r.rect.bottom())],
            Stroke::new(2.5, palette.accent),
        );
    }
}

fn draw_underline_tab_simple<T: PartialEq + Clone>(ui: &mut Ui, current: &mut T, variant: T, label: &str) {
    let active = *current == variant;
    let txt = if active {
        RichText::new(label).color(PRIMARY).size(13.0).strong()
    } else {
        RichText::new(label).color(TEXT_MID).size(13.0)
    };
    let r = ui.add(egui::Button::new(txt).fill(Color32::TRANSPARENT).frame(false).min_size(Vec2::new(0.0, 32.0)));
    if r.clicked() { *current = variant; }
    if active {
        ui.painter().line_segment(
            [Pos2::new(r.rect.left() + 4.0, r.rect.bottom()), Pos2::new(r.rect.right() - 4.0, r.rect.bottom())],
            Stroke::new(2.5, PRIMARY),
        );
    }
}

fn body_type_btn(ui: &mut Ui, label: &str, active: bool) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(12.0).color(if active { ON_PRIM_CONT } else { ON_SURF_VAR }))
            .fill(if active { PRIMARY_CONT } else { Color32::TRANSPARENT })
            .stroke(if active { Stroke::NONE } else { Stroke::new(1.0, OUTLINE_VAR) })
            .corner_radius(SHAPE_FULL)
            .min_size(Vec2::new(0.0, 26.0)),
    )
}

/// Draw an expand/collapse triangle (caret). Returns the allocated rect.
fn draw_caret(ui: &mut Ui, expanded: bool, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(12.0, 12.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let c = rect.center();
        let pts: Vec<Pos2> = if expanded {
            vec![
                Pos2::new(c.x - 3.5, c.y - 1.5),
                Pos2::new(c.x + 3.5, c.y - 1.5),
                Pos2::new(c.x, c.y + 3.0),
            ]
        } else {
            vec![
                Pos2::new(c.x - 1.5, c.y - 3.5),
                Pos2::new(c.x + 3.0, c.y),
                Pos2::new(c.x - 1.5, c.y + 3.5),
            ]
        };
        ui.painter().add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
    }
}

fn stat_chip(ui: &mut Ui, text: impl Into<String>, fill: Color32) {
    Frame::none()
        .fill(fill)
        .corner_radius(SHAPE_FULL)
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

fn thin_separator(ui: &mut Ui) { ui.add_space(6.0); }

fn format_size(bytes: usize) -> String {
    if bytes < 1024 { format!("{bytes} B") }
    else if bytes < 1024 * 1024 { format!("{:.2} KB", bytes as f64 / 1024.0) }
    else { format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0)) }
}

fn truncate(s: &str, max: usize) -> &str {
    if s.len() <= max { s } else { &s[..max] }
}

fn method_color(m: &Method) -> Color32 {
    match m {
        Method::Get     => Color32::from_rgb( 48, 209,  88),
        Method::Post    => Color32::from_rgb(255, 159,  10),
        Method::Put     => Color32::from_rgb( 10, 132, 255),
        Method::Patch   => Color32::from_rgb(191,  90, 242),
        Method::Delete  => Color32::from_rgb(255,  69,  58),
        Method::Head | Method::Options => Color32::from_rgb(99, 99, 102),
    }
}

fn method_color_from_str(s: &str) -> Color32 {
    match s {
        "GET"     => Color32::from_rgb( 48, 209,  88),
        "POST"    => Color32::from_rgb(255, 159,  10),
        "PUT"     => Color32::from_rgb( 10, 132, 255),
        "PATCH"   => Color32::from_rgb(191,  90, 242),
        "DELETE"  => Color32::from_rgb(255,  69,  58),
        _         => Color32::from_rgb(99, 99, 102),
    }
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

fn try_prettify_json(text: &str) -> Option<String> {
    let val: serde_json::Value = serde_json::from_str(text).ok()?;
    serde_json::to_string_pretty(&val).ok()
}
