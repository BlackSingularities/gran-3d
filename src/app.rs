//! Główna aplikacja: mapa 3D na całe okno i unoszący się nad nią interfejs. Dane zapisują się same
//! w miarę oglądania, a sprzątacz pilnuje limitu rozmiaru.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};

use crate::heights::Heights;
use crate::settings::{data_dir_in, Settings, LIMIT_STEPS_GB};
use crate::store::{fmt_bytes, free_space, Store};
use crate::ui::atlas::Atlas;
use crate::ui::theme;
use crate::updater;
use crate::world::World;

/// Stan aktualizacji programu.
enum Update {
    Idle,
    Checking(Arc<Mutex<Option<Result<updater::Release, String>>>>, bool),
    Available(updater::Release),
    Downloading(updater::Release, Arc<AtomicU64>, Arc<Mutex<Option<Result<PathBuf, String>>>>),
}

/// Zajętość dysku liczona w tle (przejście po tysiącach plików nie może blokować interfejsu).
struct Usage {
    bytes: AtomicU64,
    known: AtomicBool,
    busy: AtomicBool,
}

/// Przeniesienie folderu danych w tle.
struct Moving {
    to: PathBuf,
    result: Arc<Mutex<Option<Result<(), String>>>>,
    settings: Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    General,
    Map,
    Graphics,
    Performance,
    Data,
    About,
}

const PAGES: [(Page, &str, &str); 6] = [
    (Page::General, theme::icon::SLIDERS_HORIZONTAL, "Ogólne"),
    (Page::Map, theme::icon::MAP_TRIFOLD, "Mapa"),
    (Page::Graphics, theme::icon::MONITOR, "Grafika"),
    (Page::Performance, theme::icon::GAUGE, "Zasoby"),
    (Page::Data, theme::icon::HARD_DRIVE, "Dane map"),
    (Page::About, theme::icon::INFO, "O programie"),
];

/// Pytanie programu czekające na odpowiedź (okno w stylu programu – także na Androidzie).
enum AppAsk {
    /// Zmiana folderu danych: przenieść stare dane?
    Move(Settings),
    /// Nowa wersja: pobrać i zainstalować?
    Update(updater::Release),
    /// Sam komunikat.
    Info,
}

/// Otwarte ustawienia: kopia robocza i bieżąca strona.
struct SettingsView {
    draft: Settings,
    page: Page,
}

pub struct App {
    settings: Settings,
    store: Store,
    usage: Arc<Usage>,
    last_gc: Instant,
    settings_open: Option<SettingsView>,
    moving: Option<Moving>,
    /// Zrzut okna do pliku (GRAN_CAPTURE=plik.png, GRAN_CAPTURE_AFTER=sekundy) – zrzuty do dokumentacji i testy.
    capture: Option<(PathBuf, Instant, f32, bool)>,
    heights: Heights,
    world: World,
    atlas: Atlas,
    update: Update,
    feedback: crate::feedback::FeedbackUi,
    /// Przewodnik pierwszego uruchomienia: bieżący krok.
    tour: Option<usize>,
    /// Pytanie albo komunikat w oknie.
    ask: Option<(crate::ui::dialog::Ask, AppAsk)>,
    /// Ręczne sprzątanie w toku: (usunięte paczki, zwolnione bajty) po zakończeniu.
    cleaning: Option<Arc<Mutex<Option<(usize, u64)>>>>,
}

/// Wersja ekranu powitalnego: większa – pokaż go raz także osobom, które przewodnik już widziały.
/// 2 – położenie GPS, nagrywanie przejść i zegarki (dotychczasowi użytkownicy widzą od razu ten krok).
/// 3 – GRAŃ Studio (Windows; kto widział wersję 2, zaczyna od kroku o Studio).
const WELCOME: u32 = 3;

/// Krok przewodnika o położeniu, nagrywaniu i zegarkach.
const TOUR_GPS_STEP: usize = 6;
/// Krok przewodnika o GRAŃ Studio (tylko Windows, tylko konta bez dostępu).
const TOUR_STUDIO_STEP: usize = 7;

/// Klucz ustawień widoku; nowy układ zaczyna od nowych domyślnych.
const PREFS_KEY: &str = "atlas2";

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        let settings = Settings::load();
        crate::limits::apply(settings.resources);
        let store = Store::new(&settings.data_dir);
        let heights = Heights::new(store.clone());
        let world = World::new(heights.clone(), cc.egui_ctx.clone());
        let prefs = cc.storage.and_then(|s| eframe::get_value::<crate::ui::atlas::Prefs>(s, PREFS_KEY));
        let atlas = Atlas::new(heights.clone(), world.clone(), prefs);
        updater::cleanup();
        let mut app = Self {
            heights,
            world,
            atlas,
            update: Update::Idle,
            feedback: Default::default(),
            tour: None,
            ask: None,
            cleaning: None,
            settings,
            store,
            usage: Arc::new(Usage {
                bytes: AtomicU64::new(0),
                known: AtomicBool::new(false),
                busy: AtomicBool::new(false),
            }),
            last_gc: Instant::now(),
            settings_open: None,
            moving: None,
            capture: std::env::var_os("GRAN_CAPTURE").map(|p| {
                (
                    PathBuf::from(p),
                    Instant::now(),
                    std::env::var("GRAN_CAPTURE_AFTER")
                        .ok()
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(6.0),
                    false,
                )
            }),
        };
        app.collect_garbage();
        // zrzuty do dokumentacji: skala interfejsu z GRAN_ZOOM
        if let Some(z) = std::env::var("GRAN_ZOOM").ok().and_then(|z| z.parse::<f32>().ok()) {
            app.atlas.prefs.ui_scale = z.clamp(crate::ui::atlas::UI_SCALE_MIN, crate::ui::atlas::UI_SCALE_MAX);
        }
        // link gran:// z wiersza poleceń (kliknięty w systemie)
        if let Some(l) = std::env::args().find(|a| a.starts_with("gran://")) {
            app.atlas.apply_link(&l);
        }
        // plik śladu otwarty z Eksploratora („Otwórz za pomocą”, dwuklik na .gpx)
        if let Some(f) = std::env::args().skip(1).map(PathBuf::from).find(|p| crate::formats::is_track_file(p) && p.is_file()) {
            app.atlas.import_track(&f);
        }
        // przewodnik dla nowych, a powitanie (autor, wsparcie, zgłoszenia) raz także dla dotychczasowych
        let unseen = !app.settings.tour_done || app.settings.welcome < WELCOME;
        // kto przewodnik już widział, zaczyna od nowości (położenie, nagrywanie, zegarki)
        // (kto widział wersję 2, zaczyna od kroku o Studio; bez niego to już ostatni krok – wsparcie)
        let first = match (app.settings.tour_done, app.settings.welcome) {
            (false, _) => 0,
            (true, 2) => TOUR_STUDIO_STEP,
            _ => TOUR_GPS_STEP,
        };
        app.tour = if unseen && std::env::var_os("GRAN_CAPTURE").is_none() { Some(first) } else { None };
        // zrzuty do dokumentacji: przewodnik na wybranym kroku (GRAN_TOUR=0…)
        if let Some(n) = std::env::var("GRAN_TOUR").ok().and_then(|n| n.parse::<usize>().ok()) {
            app.tour = Some(n);
        }
        // komputer: baner z kodem QR wersji na Androida przy kilku pierwszych uruchomieniach
        if std::env::var_os("GRAN_CAPTURE").is_none() {
            crate::ui::phone::start(app.settings.android_banner, app.settings.android_banner_off);
        }
        if app.settings.auto_update && std::env::var_os("GRAN_CAPTURE").is_none() {
            app.check_updates(false);
        }
        app
    }

    // ------------------------------------------------------------------ dane

    /// Sprzątanie do limitu (najdawniej używane kafle) i przeliczenie zajętości, w tle.
    fn collect_garbage(&mut self) {
        self.last_gc = Instant::now();
        if self.usage.busy.swap(true, Ordering::Relaxed) {
            return;
        }
        let (store, limit, usage) = (self.store.clone(), self.settings.limit_bytes(), self.usage.clone());
        thread::spawn(move || {
            let (n, freed) = store.collect_garbage(limit);
            if n > 0 {
                log::info!("sprzątanie: usunięto {n} paczek ({})", fmt_bytes(freed));
            }
            usage.bytes.store(store.usage(), Ordering::Relaxed);
            usage.known.store(true, Ordering::Relaxed);
            usage.busy.store(false, Ordering::Relaxed);
        });
    }

    // ------------------------------------------------------------------ ustawienia i przenoszenie

    fn open_settings(&mut self, page: Page) {
        self.settings_open = Some(SettingsView { draft: self.settings.clone(), page });
    }

    fn apply_settings(&mut self, next: Settings) {
        let moved = next.data_dir != self.settings.data_dir;
        if moved
            && Path::new(&self.settings.data_dir).exists()
            && self.usage.bytes.load(Ordering::Relaxed) > 0
        {
            let ask = crate::ui::dialog::Ask::new(
                crate::i18n::tr("Nowe miejsce na dane"),
                tf!("Przenieść zapisane dane do nowego miejsca?\n\nZ: {}\nDo: {}\n\n„Przenieś” – dane trafią do nowego miejsca, a stare zostanie usunięte.\n„Zacznij od nowa” – nowe miejsce wypełni się od początku, stare dane zostaną na miejscu.", self.settings.data_dir.display(), next.data_dir.display()),
                &["Przenieś", "Zacznij od nowa", "Anuluj"],
            );
            self.ask = Some((ask, AppAsk::Move(next)));
            return;
        }
        self.commit_settings(next);
    }

    fn commit_settings(&mut self, next: Settings) {
        let moved = next.data_dir != self.settings.data_dir;
        if next.lang != self.settings.lang {
            crate::i18n::set(if next.lang.is_empty() { crate::i18n::system() } else { &next.lang });
        }
        crate::limits::apply(next.resources);
        self.settings = next;
        if let Err(e) = self.settings.save() {
            self.atlas.notify(tf!("Nie udało się zapisać ustawień: {}", e));
        }
        if moved {
            self.store = Store::new(&self.settings.data_dir);
            self.heights.set_store(self.store.clone());
            self.atlas.offline.set_store(self.store.clone());
            self.world.reset();
            if let Some(r) = &mut self.atlas.renderer {
                r.tiles.reset();
            }
        }
        self.collect_garbage();
    }

    fn start_move(&mut self, next: Settings) {
        let (from, to) = (self.settings.data_dir.clone(), next.data_dir.clone());
        let result = Arc::new(Mutex::new(None));
        let r = result.clone();
        thread::spawn(move || {
            *r.lock().unwrap() = Some(move_dir(&from, &to).map_err(|e| e.to_string()));
        });
        self.moving = Some(Moving {
            to: next.data_dir.clone(),
            result,
            settings: next,
        });
    }

    // ------------------------------------------------------------------ widoki

    /// Górny pasek z prawą częścią: ustawienia, pomoc, aktualizacja (rysowane od prawej).
    fn top_bar(&mut self, ctx: &egui::Context) {
        let mut offer = None;
        let mut settings = false;
        let update = &self.update;
        crate::ui::panels::top_bar(&mut self.atlas, ctx, |atlas, ui| {
            if atlas.compact {
                if theme::tool_tile(ui, theme::icon::GEAR, crate::i18n::tr("Ustawienia"), false, 52.0).clicked() {
                    settings = true;
                }
                if theme::tool_tile(ui, theme::icon::QUESTION, crate::i18n::tr("Pomoc"), atlas.help, 46.0).clicked() {
                    atlas.help = !atlas.help;
                }
            } else {
                if theme::icon_button(ui, theme::icon::GEAR, false).on_hover_text(crate::i18n::tr("Ustawienia (Ctrl+,)")).clicked() {
                    settings = true;
                }
                if theme::icon_button(ui, theme::icon::QUESTION, atlas.help).on_hover_text(crate::i18n::tr("Skróty i sterowanie (?)")).clicked() {
                    atlas.help = !atlas.help;
                }
            }
            if let Update::Available(rel) = update {
                // telefon: kafelek z ikoną i numerem wersji jak sąsiednie przyciski (pełny napis się nie mieścił)
                let clicked = if atlas.compact {
                    theme::tool_tile(ui, theme::icon::ARROW_CIRCLE_UP, &rel.version, true, 52.0).on_hover_text(tf!("Aktualizacja {}", rel.version)).clicked()
                } else {
                    ui.add(theme::primary(&tf!("Aktualizacja {}", rel.version))).clicked()
                };
                if clicked {
                    offer = Some(rel.clone());
                }
            }
        });
        if settings {
            self.open_settings(Page::General);
        }
        if let Some(rel) = offer {
            self.offer_update(rel);
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let Some(view) = &mut self.settings_open else {
            return;
        };
        let mut close = false;
        let mut save = false;
        let mut check = false;
        let mut report = false;
        let mut tour = false;
        let mut clean = false;
        let used = self.usage.bytes.load(Ordering::Relaxed);
        let known = self.usage.known.load(Ordering::Relaxed);
        let current_limit = self.settings.limit_gb;
        // okno otwarte z ustawień (konto, polityka, zgłoszenie) leży nad nimi – Escape zamyka tylko je
        let child_open = self.atlas.account_form.is_some() || self.atlas.privacy_open || self.feedback.is_open();
        let atlas = &mut self.atlas;
        let compact = theme::compact(ctx);
        let margin = if compact { 12 } else { 18 };
        // ustawienia na cały ekran (z ominięciem pasków systemu): więcej miejsca na opcje, bez przewijania
        // małego okna na tablecie i telefonie
        let screen = ctx.screen_rect();
        let (safe_top, safe_bottom) = (atlas.safe_top, atlas.safe_bottom);
        let modal = egui::Modal::new(egui::Id::new("ustawienia"))
            .frame(theme::glass().corner_radius(egui::CornerRadius::same(if compact { 0 } else { 14 })).inner_margin(egui::Margin::same(margin)))
            .show(ctx, |ui| {
            let edge = if compact { 0.0 } else { 16.0 };
            let full_w = (screen.width() - 2.0 * (margin as f32 + edge)).max(200.0);
            let chrome = if compact { 136.0 } else { 150.0 };
            let body_h = (screen.height() - safe_top - safe_bottom - 2.0 * (margin as f32 + edge) - chrome).max(240.0);
            if compact {
                ui.add_space(safe_top);
            }
            ui.set_width(full_w);
            if compact {
                // telefon: ikona ustawień zamiast tytułu, strony jako same ikony (otwarta – z nazwą), zamykanie samym X
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(30.0, 44.0), egui::Sense::hover());
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, theme::icon::GEAR, egui::FontId::proportional(22.0), theme::BRASS);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if bare_icon(ui, theme::icon::X).on_hover_text(crate::i18n::tr("Zamknij bez zapisywania (Esc)")).clicked() {
                            close = true;
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            egui::ScrollArea::horizontal().id_salt("strony-ustawien").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    for (page, glyph, name) in PAGES {
                                        if page_tab(ui, glyph, crate::i18n::tr(name), view.page == page).clicked() {
                                            view.page = page;
                                        }
                                    }
                                });
                            });
                        });
                    });
                });
                ui.add_space(6.0);
            } else {
                ui.horizontal(|ui| {
                    ui.heading(crate::i18n::tr("Ustawienia"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if bare_icon(ui, theme::icon::X).on_hover_text(crate::i18n::tr("Zamknij bez zapisywania (Esc)")).clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(8.0);
            }
            ui.horizontal_top(|ui| {
                if !compact {
                    ui.allocate_ui_with_layout(egui::vec2(180.0, body_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(180.0);
                        for (page, glyph, name) in PAGES {
                            if theme::row_button(ui, glyph, crate::i18n::tr(name), view.page == page).clicked() {
                                view.page = page;
                            }
                        }
                    });
                    ui.add_space(12.0);
                }
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), body_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_height(body_h);
                    let content_w = ui.available_width() - theme::SCROLL_GUTTER;
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                      // nic nie rozpycha treści poza okno (długie napisy się łamią)
                      ui.set_max_width(content_w);
                      match view.page {
                        Page::General => {
                            ui.label(theme::kicker(crate::i18n::tr("Język / Language")));
                            ui.horizontal_wrapped(|ui| {
                                let cur = if view.draft.lang.is_empty() { crate::i18n::system() } else { view.draft.lang.as_str() };
                                let mut pick = None;
                                for l in crate::i18n::LANGS {
                                    if ui.selectable_label(cur == l.code, l.name).clicked() {
                                        pick = Some(l.code);
                                    }
                                }
                                if let Some(c) = pick {
                                    view.draft.lang = c.to_string();
                                }
                            });
                            ui.add_space(12.0);
                            ui.label(theme::kicker(crate::i18n::tr("Dostępność")));
                            theme::switch(ui, &mut atlas.prefs.high_contrast, if crate::platform::MOBILE { crate::i18n::tr("Wysoki kontrast") } else { crate::i18n::tr("Wysoki kontrast (Ctrl+H)") });
                            ui.horizontal_wrapped(|ui| {
                                ui.label(crate::i18n::tr("Wielkość interfejsu"));
                                ui.add(
                                    egui::Slider::new(&mut atlas.prefs.ui_scale, crate::ui::atlas::UI_SCALE_MIN..=crate::ui::atlas::UI_SCALE_MAX)
                                        .step_by(0.05)
                                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                                );
                            });
                            if !crate::platform::MOBILE {
                                theme::para(ui, crate::i18n::tr("Skróty: Ctrl+= powiększa, Ctrl+− pomniejsza, Ctrl+0 przywraca. Wszystkie polecenia są też w palecie (Ctrl+K), a Tab przechodzi po kontrolkach paneli."));
                            }
                            ui.add_space(12.0);
                            ui.label(theme::kicker(crate::i18n::tr("Program")));
                            theme::switch(ui, &mut view.draft.auto_update, crate::i18n::tr("Sprawdzaj aktualizacje"));
                            if crate::platform::MOBILE {
                                theme::switch(ui, &mut view.draft.gles, crate::i18n::tr("Tryb zgodności grafiki (OpenGL ES)"));
                                theme::para(ui, crate::i18n::tr("Włącz, jeśli mapa miga, jest czarna albo program się zamyka. Zmiana działa po ponownym uruchomieniu."));
                            }
                            if !crate::platform::MOBILE {
                                theme::switch(ui, &mut view.draft.vsync, crate::i18n::tr("Synchronizacja z monitorem"));
                                theme::para(ui, crate::i18n::tr("Bez synchronizacji więcej klatek na sekundę, ale możliwe rozrywanie obrazu. Zmiana działa po ponownym uruchomieniu."));
                            }
                            ui.add_space(12.0);
                            ui.label(theme::kicker(crate::i18n::tr("Pomoc")));
                            if ui.button(theme::ic(theme::icon::SIGNPOST, "Pokaż przewodnik od początku")).clicked() {
                                tour = true;
                            }
                        }
                        Page::Map => crate::ui::panels::map_settings(atlas, ui),
                        Page::Graphics => crate::ui::panels::graphics(atlas, ui),
                        Page::Performance => {
                            ui.label(theme::kicker(crate::i18n::tr("Limit zużycia zasobów")));
                            theme::para(ui, crate::i18n::tr("Ile pamięci RAM, pamięci karty graficznej i wątków pobierania może zająć GRAŃ. Niższy poziom odciąża słabszy komputer kosztem wolniejszego doczytywania mapy."));
                            ui.add_space(6.0);
                            for (i, (name, desc)) in crate::limits::LEVELS.iter().enumerate() {
                                let on = view.draft.resources == i as u8;
                                if theme::option_card(ui, name, desc, on).clicked() {
                                    view.draft.resources = i as u8;
                                }
                            }
                            theme::para(ui, crate::i18n::tr("Limit pamięci działa po zapisaniu; liczba wątków pobierania zmienia się po ponownym uruchomieniu."));
                            ui.add_space(12.0);
                            ui.label(theme::kicker(crate::i18n::tr("Doczytywanie z wyprzedzeniem")));
                            theme::para(ui, crate::i18n::tr("W tle, z najniższym priorytetem, program pobiera okolicę poza kadrem, żeby po obrocie lub przesunięciu obraz był od razu."));
                            ui.horizontal(|ui| {
                                for (v, name) in [(0u8, crate::i18n::tr("Wyłączone")), (1, crate::i18n::tr("Lekkie")), (2, crate::i18n::tr("Mocne"))] {
                                    if ui.selectable_label(atlas.prefs.prefetch == v, name).clicked() {
                                        atlas.prefs.prefetch = v;
                                    }
                                }
                            });
                        }
                        Page::Data => {
                            ui.label(theme::kicker(crate::i18n::tr("Zajęte miejsce")));
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(if known { fmt_bytes(used) } else { "…".into() }).size(22.0).strong());
                                ui.label(RichText::new(tf!("z {} GB", current_limit)).color(theme::paper_3()));
                            });
                            let limit = current_limit as u64 * (1 << 30);
                            theme::bar(ui, used as f32 / limit as f32, theme::BRASS);
                            ui.add_space(12.0);
                            ui.label(theme::kicker(crate::i18n::tr("Limit danych")));
                            let mut idx = LIMIT_STEPS_GB.iter().position(|&g| g >= view.draft.limit_gb).unwrap_or(LIMIT_STEPS_GB.len() - 1);
                            ui.horizontal(|ui| {
                                if ui.add(egui::Slider::new(&mut idx, 0..=LIMIT_STEPS_GB.len() - 1).show_value(false)).changed() {
                                    view.draft.limit_gb = LIMIT_STEPS_GB[idx];
                                }
                                ui.label(RichText::new(format!("{} GB", view.draft.limit_gb)).strong());
                            });
                            theme::para(ui, crate::i18n::tr("Mapy zapisują się same podczas oglądania. Po przekroczeniu limitu najdawniej używane dane są usuwane."));
                            ui.add_space(12.0);
                            ui.label(theme::kicker(crate::i18n::tr(if crate::platform::MOBILE { "Miejsce na dane" } else { "Folder danych" })));
                            let choices = crate::platform::storage_choices();
                            if choices.is_empty() {
                                ui.add(egui::Label::new(RichText::new(view.draft.data_dir.display().to_string()).monospace()).wrap());
                                if let Some(f) = free_space(&view.draft.data_dir) {
                                    ui.label(RichText::new(tf!("Wolne miejsce: {}", fmt_bytes(f))).small().color(theme::paper_3()));
                                }
                                if ui.button(theme::ic(theme::icon::FOLDER_OPEN, "Zmień folder…")).clicked() {
                                    if let Some(p) = crate::platform::pick_folder(crate::i18n::tr("Folder na dane map GRANIA")) {
                                        view.draft.data_dir = data_dir_in(&p);
                                    }
                                }
                            } else {
                                // Android: pamięć wewnętrzna i karty SD (foldery aplikacji)
                                for c in choices {
                                    let dir = c.path.join(crate::settings::DATA_SUBDIR);
                                    let free = free_space(&c.path).map(|f| tf!("wolne: {}", fmt_bytes(f))).unwrap_or_default();
                                    let desc = format!("{}\n{}", free, c.path.display());
                                    if theme::option_card(ui, &c.label, &desc, view.draft.data_dir == dir).clicked() {
                                        view.draft.data_dir = dir;
                                    }
                                }
                                theme::para(ui, crate::i18n::tr("Dane na karcie pamięci znikną po wyjęciu karty albo odinstalowaniu GRANI."));
                            }
                            ui.add_space(12.0);
                            ui.label(theme::kicker(crate::i18n::tr("Sprzątanie")));
                            if ui.button(theme::ic(theme::icon::BROOM, "Wyczyść stare dane teraz")).on_hover_text(crate::i18n::tr("Usuwa najdawniej używane dane ponad limit (obszary offline zostają)")).clicked() {
                                clean = true;
                            }
                            ui.add_space(12.0);
                            ui.label(theme::kicker(crate::i18n::tr("Mapy offline")));
                            crate::ui::panels::offline_areas(atlas, ui);
                        }
                        Page::About => {
                            ui.label(RichText::new(tf!("GRAŃ {}", crate::app_version())).size(22.0).strong());
                            if ui.button(theme::ic(theme::icon::ARROWS_CLOCKWISE, "Sprawdź aktualizacje")).clicked() {
                                check = true;
                            }
                            if ui.button(theme::ic(theme::icon::BUG, "Zgłoś błąd lub sugestię…")).clicked() {
                                report = true;
                            }
                            if ui.button(theme::ic(theme::icon::SHIELD_CHECK, "Polityka prywatności")).clicked() {
                                atlas.privacy_open = true;
                            }
                            ui.add_space(12.0);
                            ui.label(theme::kicker(crate::i18n::tr("Konto")));
                            let acc = atlas.points.account().clone();
                            if acc.logged_in() {
                                ui.label(RichText::new(tf!("Zalogowano jako {} ({})", acc.name(), acc.email())).small().color(theme::paper_3()));
                                ui.horizontal_wrapped(|ui| {
                                    if ui.button(theme::ic(theme::icon::SIGN_OUT, "Wyloguj")).clicked() {
                                        acc.logout();
                                    }
                                    if ui.button(theme::ic(theme::icon::TRASH, "Usuń konto…")).clicked() {
                                        crate::ui::panels::open_account(atlas, crate::ui::atlas::AccountMode::Delete);
                                    }
                                });
                            } else {
                                theme::para(ui, crate::i18n::tr("Konto jest potrzebne tylko do dodawania punktów, komentarzy, zdjęć i ocen."));
                                if ui.button(theme::ic(theme::icon::SIGN_IN, "Zaloguj się lub załóż konto")).clicked() {
                                    crate::ui::panels::open_account(atlas, crate::ui::atlas::AccountMode::Login);
                                }
                            }
                            ui.add_space(12.0);
                            ui.label(theme::kicker(crate::i18n::tr("Autor")));
                            if ui.link("redzikowski.com").clicked() {
                                crate::platform::open_url(&"https://redzikowski.com");
                            }
                            ui.label(RichText::new("kontakt@redzikowski.com").small().color(theme::paper_3()));
                            if ui.add(theme::primary(&theme::ic(theme::icon::COFFEE, "Postaw kawę"))).clicked() {
                                crate::platform::open_url(&"https://buycoffee.to/adamredzikowski");
                            }
                            if ui.add(egui::Button::new("PayPal").min_size(egui::vec2(0.0, 34.0))).clicked() {
                                crate::platform::open_url(&"https://paypal.me/AdamRedzikowski");
                            }
                            if !crate::platform::MOBILE {
                                ui.add_space(12.0);
                                ui.label(theme::kicker(crate::i18n::tr("GRAŃ na telefonie")));
                                theme::para(ui, crate::i18n::tr("Wersja na Androida: zeskanuj kod QR telefonem albo otwórz stronę pobierania."));
                                if ui.button(theme::ic(theme::icon::QR_CODE, "Pokaż kod QR")).clicked() {
                                    crate::ui::phone::open();
                                    close = true;
                                }
                            }
                            if crate::studio::SUPPORTED && !crate::studio::allowed(atlas.points.account()) {
                                ui.add_space(12.0);
                                ui.label(theme::kicker(crate::i18n::tr("GRAŃ Studio")));
                                theme::para(ui, crate::i18n::tr("Modele 3D terenu do druku, mapy wektorowe i przekroje z dowolnego miejsca – dostęp na prośbę."));
                                if ui.button(theme::ic(theme::icon::CUBE, "Więcej o Studio")).clicked() {
                                    atlas.studio_intro = true;
                                    close = true;
                                }
                            }
                            ui.add_space(12.0);
                            ui.label(theme::kicker(crate::i18n::tr("Źródła danych")));
                            theme::para(ui, crate::i18n::tr("Teren: Mapterhorn z modeli DMR 5.0 ÚGKK SR (CC BY 4.0), NMT GUGiK i DMR 4G ČÚZK (CC BY 4.0), zapasowo Terrarium/AWS Open Data. Zdjęcia: Esri World Imagery (© Esri, Maxar, Earthstar Geographics), opcjonalne ortofoto: GUGiK, ČÚZK, ÚGKK SR, basemap.at, swisstopo (SWISSIMAGE), Provincia autonoma di Bolzano. Komunikat turystyczny: TPN. Nazwy: OpenFreeMap, OpenMapTiles. Szlaki i punkty: © OpenStreetMap (ODbL). Wyszukiwanie: Nominatim."));
                        }
                      }
                    });
                });
            });
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                save = ui.add(theme::primary(crate::i18n::tr("Zapisz"))).clicked();
                if ui.button(crate::i18n::tr("Anuluj")).clicked() {
                    close = true;
                }
            });
        });
        if save {
            let next = self.settings_open.take().unwrap().draft;
            self.apply_settings(next);
        } else if close || (modal.should_close() && !child_open) {
            self.settings_open = None;
        }
        if check {
            self.check_updates(true);
        }
        if report {
            self.feedback.open();
        }
        if tour {
            self.settings_open = None;
            self.tour = Some(0);
        }
        if clean {
            self.clean_now();
        }
    }

    /// Ręczne sprzątanie: do 90% limitu, z komunikatem o wyniku.
    fn clean_now(&mut self) {
        if self.usage.busy.swap(true, Ordering::Relaxed) {
            return;
        }
        let (store, limit, usage) = (self.store.clone(), self.settings.limit_bytes(), self.usage.clone());
        // poniżej limitu też sprzątamy do 90% – „wyczyść teraz” ma dać miejsce
        let target = limit.min(store.usage().saturating_mul(9) / 10);
        let done = Arc::new(Mutex::new(None));
        let d = done.clone();
        thread::spawn(move || {
            let r = store.collect_garbage(target);
            usage.bytes.store(store.usage(), Ordering::Relaxed);
            usage.known.store(true, Ordering::Relaxed);
            usage.busy.store(false, Ordering::Relaxed);
            *d.lock().unwrap() = Some(r);
        });
        self.cleaning = Some(done);
    }

    fn moving_overlay(&mut self, ctx: &egui::Context) {
        let Some(m) = &self.moving else { return };
        let done = m.result.lock().unwrap().take();
        egui::Window::new(crate::i18n::tr("Przenoszenie danych"))
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(theme::fit(ctx, 460.0));
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tf!("Przenoszenie danych do {}…", m.to.display()));
                });
            });
        ctx.request_repaint_after(Duration::from_millis(200));
        if let Some(r) = done {
            let m = self.moving.take().unwrap();
            match r {
                Ok(()) => self.commit_settings(m.settings),
                Err(e) => {
                    let ask = crate::ui::dialog::Ask::info(crate::i18n::tr("Przenoszenie danych"), tf!("Nie udało się przenieść danych:\n{}\n\nDane, których nie przeniesiono, zostały w dotychczasowym folderze.", e));
                    self.ask = Some((ask, AppAsk::Info));
                }
            }
        }
    }

    /// Sprawdzenie aktualizacji w tle; `manual` – komunikat także gdy brak nowszej wersji.
    fn check_updates(&mut self, manual: bool) {
        if matches!(self.update, Update::Checking(..) | Update::Downloading(..)) {
            return;
        }
        let slot = Arc::new(Mutex::new(None));
        let s = slot.clone();
        thread::spawn(move || {
            *s.lock().unwrap() = Some(updater::latest());
        });
        self.update = Update::Checking(slot, manual);
    }

    fn offer_update(&mut self, rel: updater::Release) {
        let size = if rel.size > 0 { format!(" ({} MB)", rel.size / (1 << 20)) } else { String::new() };
        let how = if crate::platform::IOS {
            crate::i18n::tr("Otworzę stronę pobierania – nową wersję zainstalujesz tak samo jak poprzednią (AltStore lub Sideloadly).")
        } else if crate::platform::MOBILE {
            crate::i18n::tr("Instalację potwierdzisz w oknie systemu Android.")
        } else {
            crate::i18n::tr("Instalacja wymaga potwierdzenia uprawnień administratora.")
        };
        let mut text = tf!("Dostępna jest nowa wersja {}. Masz wersję {}.\n\nPobrać i zainstalować aktualizację{}? Dane map i ustawienia zostaną zachowane.", rel.version, updater::current(), size);
        text.push(' ');
        text.push_str(how);
        let notes = rel.notes.trim();
        if !notes.is_empty() {
            text.push_str("\n\n");
            text.push_str(&notes.chars().take(900).collect::<String>());
        }
        let buttons: &[&str] = if crate::platform::IOS { &["Otwórz stronę pobierania", "Później"] } else { &["Pobierz i zainstaluj", "Później"] };
        let ask = crate::ui::dialog::Ask::new(crate::i18n::tr("Aktualizacja GRANI"), text, buttons);
        self.update = Update::Available(rel.clone());
        self.ask = Some((ask, AppAsk::Update(rel)));
    }

    fn start_update(&mut self, rel: updater::Release) {
        // iOS: aplikacji spoza App Store nie da się zaktualizować z jej wnętrza
        if crate::platform::IOS {
            let _ = crate::platform::install_update(std::path::Path::new(""));
            self.update = Update::Available(rel);
            return;
        }
        let progress = Arc::new(AtomicU64::new(0));
        let slot = Arc::new(Mutex::new(None));
        let (p, s, r) = (progress.clone(), slot.clone(), rel.clone());
        thread::spawn(move || {
            *s.lock().unwrap() = Some(updater::download(&r, p));
        });
        self.update = Update::Downloading(rel, progress, slot);
    }

    fn update_ui(&mut self, ctx: &egui::Context) {
        let mut next = None;
        match &self.update {
            Update::Checking(slot, manual) => {
                let manual = *manual;
                let r = slot.lock().unwrap().take();
                match r {
                    Some(Ok(rel)) if updater::cmp_version(&rel.version, updater::current()) > 0 => {
                        next = Some(if manual {
                            Err(rel)
                        } else {
                            self.atlas.notify(tf!("Dostępna jest nowa wersja {} – przycisk „Aktualizacja” u góry.", rel.version));
                            Ok(Update::Available(rel))
                        });
                    }
                    Some(Ok(_)) => {
                        if manual {
                            self.atlas.notify(tf!("Masz najnowszą wersję ({}).", updater::current()));
                        }
                        next = Some(Ok(Update::Idle));
                    }
                    Some(Err(e)) => {
                        if manual {
                            self.atlas.notify(tf!("Nie udało się sprawdzić aktualizacji: {}", e));
                        } else {
                            log::warn!("aktualizacje: {e}");
                        }
                        next = Some(Ok(Update::Idle));
                    }
                    None => ctx.request_repaint_after(Duration::from_millis(300)),
                }
            }
            Update::Downloading(rel, progress, slot) => {
                let got = progress.load(Ordering::Relaxed);
                let total = rel.size.max(1);
                let version = rel.version.clone();
                let w = theme::fit(ctx, 380.0);
                egui::Window::new(crate::i18n::tr("Aktualizacja"))
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.set_width(w);
                        ui.label(tf!("Pobieranie wersji {}…", version));
                        theme::bar(ui, got as f32 / total as f32, theme::BRASS);
                        ui.label(RichText::new(format!("{} z {}", fmt_bytes(got), fmt_bytes(total))).small().color(theme::paper_3()));
                    });
                ctx.request_repaint_after(Duration::from_millis(200));
                let done = slot.lock().unwrap().take();
                if let Some(r) = done {
                    next = Some(Ok(Update::Idle));
                    match r.and_then(|p| updater::run_installer(&p)) {
                        Ok(()) if crate::platform::CLOSE_FOR_UPDATE => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                        Ok(()) => {}
                        Err(e) => {
                            let ask = crate::ui::dialog::Ask::info(crate::i18n::tr("Aktualizacja GRANI"), tf!("Nie udało się zainstalować aktualizacji: {}", e));
                            self.ask = Some((ask, AppAsk::Info));
                        }
                    }
                }
            }
            _ => {}
        }
        match next {
            Some(Ok(u)) => self.update = u,
            Some(Err(rel)) => {
                self.update = Update::Idle;
                self.offer_update(rel);
            }
            None => {}
        }
    }

    /// Przewodnik pierwszego uruchomienia: powitanie z informacją o autorze, podstawy obsługi,
    /// punkty i mapy offline, na koniec wsparcie i zgłaszanie błędów.
    fn tour_ui(&mut self, ctx: &egui::Context) {
        use crate::i18n::tr;
        let Some(step) = self.tour else { return };
        if self.settings_open.is_some() || self.moving.is_some() {
            return;
        }
        let mobile = crate::platform::MOBILE;
        let mut steps: Vec<(&str, &str, &str)> = vec![
            (theme::icon::MOUNTAINS, "Witaj w GRANI", "Trójwymiarowy atlas gór z prawdziwym modelem terenu, znakowanymi szlakami i trasami z wariantami – na Windows i Androida. W kilku krokach pokażę, jak z niego korzystać."),
            if mobile {
                (theme::icon::HAND_GRABBING, "Poruszanie mapą", "Jeden palec – przesuwanie. Dwa palce: rozsuwanie przybliża, obrót palców obraca mapę, przesuwanie w górę i w dół zmienia nachylenie. Przytrzymaj palec na miejscu, żeby je zaznaczyć i zobaczyć szczegóły.")
            } else {
                (theme::icon::HAND_GRABBING, "Poruszanie mapą", "Lewy przycisk – przesuwanie (chwytasz teren). Prawy przycisk – obrót wokół chwyconego punktu. Kółko – przybliżanie do kursora, dwuklik – przybliżenie do punktu. Klawisze: strzałki, Q E, PgUp PgDn.")
            },
            if mobile {
                (theme::icon::PATH, "Planowanie trasy", "Wybierz „Trasa” w dolnym pasku i przytrzymuj palec na mapie: start, punkty pośrednie, cel. Punkty można przeciągać. Trasę zapiszesz w bibliotece albo wyeksportujesz do GPX, KML lub FIT.")
            } else {
                (theme::icon::PATH, "Planowanie trasy", "Wybierz narzędzie trasy (klawisz 2) i klikaj na mapie: start, punkty pośrednie, cel. Punkty można przeciągać, Ctrl+Z cofa zmianę, Ctrl+Y ją ponawia. Trasę zapiszesz w bibliotece (Ctrl+S) albo wyeksportujesz do GPX, KML lub GeoJSON.")
            },
            (theme::icon::MAP_PIN_PLUS, "Punkty i komentarze", "Narzędzie „Punkty” pozwala opisać miejsce dla innych turystów: utrudnienie na szlaku, źródło, punkt widokowy. Cudze punkty możesz ocenić (+1 / −1) i skomentować, a nieprawdziwy albo obraźliwy wpis – zgłosić przyciskiem „Zgłoś” w szczegółach punktu. Wpisy sprawdzam przed publikacją."),
            (theme::icon::DOWNLOAD_SIMPLE, "Mapy offline", "„Mapy offline” pobiera zaznaczony obszar – teren, zdjęcia, szlaki i nazwy – żeby działał bez internetu. Pobrane obszary nie znikają przy sprzątaniu danych, a tryb offline całkowicie odcina sieć."),
            if mobile {
                (theme::icon::PERSON_SIMPLE_WALK, "Spacer i biblioteka", if crate::platform::IOS { "Przycisk „Spacer” stawia Cię na terenie: drążek na ekranie – chodzenie, przeciąganie palcem – rozglądanie. Biblioteka trzyma zapisane trasy, miejsca i widoki." } else { "Przycisk „Spacer” stawia Cię na terenie: drążek na ekranie – chodzenie, przeciąganie palcem – rozglądanie. Biblioteka trzyma zapisane trasy, miejsca i widoki. Przycisk „wstecz” zamyka kolejne okna i panele." })
            } else {
                (theme::icon::PERSON_SIMPLE_WALK, "Spacer i skróty", "Przycisk z idącą postacią stawia Cię na terenie: W A S D – chodzenie, Shift – bieg, spacja – skok. Biblioteka (B) trzyma zapisane trasy, miejsca i widoki. F11 – pełny ekran, ? – wszystkie skróty.")
            },
            if mobile {
                (theme::icon::RECORD, "Położenie i nagrywanie przejść", "Przycisk z celownikiem przy sterowaniu kamerą pokazuje, gdzie jesteś: drugie dotknięcie obraca mapę kompasem. „Nagraj” na pasku zapisuje przejście – czas, dystans, podejścia i prędkość – także przy wyłączonym ekranie. Nagrania trafiają do biblioteki, skąd wyślesz je jako FIT albo GPX do Garmin Connect, Suunto, Coros, Stravy i na zegarek; aktywność z zegarka wczytasz z powrotem. Położenie zostaje w telefonie.")
            } else {
                (theme::icon::WATCH, "Zegarek i nagrane przejścia", "Trasę wyślesz na zegarek jako kurs FIT (Garmin, Suunto, Wahoo, Coros). Aktywność z zegarka albo z innej aplikacji (FIT, GPX z czasem) wczytasz w bibliotece do nagranych przejść – ze statystykami, profilem i eksportem. Na telefonie GRAŃ sam pokazuje położenie i nagrywa przejścia z GPS.")
            },
            (theme::icon::HEART, "Wsparcie i kontakt", "GRAŃ tworzę sam, po godzinach, i udostępniam za darmo. Jeśli program Ci się przydaje, możesz postawić mi kawę. Błąd albo pomysł na nową funkcję zgłosisz z ustawień (O programie → Zgłoś błąd lub sugestię) – zgłoszenie trafia prosto do mnie. Przewodnik obejrzysz ponownie z ustawień."),
        ];
        // komputer bez dostępu do Studio: krok o Studio przed wsparciem
        let studio_step = crate::studio::SUPPORTED && !crate::studio::allowed(self.atlas.points.account());
        if studio_step {
            steps.insert(TOUR_STUDIO_STEP, (theme::icon::CUBE, "GRAŃ Studio", "Na komputerze z Windows GRAŃ ma też Studio: z dowolnego wycinka terenu przygotowuje modele 3D do druku (STL, OBJ, GLB), mapy wektorowe z warstwicami i cieniowaniem (SVG, PDF, DXF), przekroje i mapy wysokości. Studio udostępniam na prośbę – jeśli chcesz z niego korzystać, napisz do mnie. Przycisk Studio na górnym pasku pokazuje przykładową mapę i sposób kontaktu."));
        }
        let step = step.min(steps.len() - 1);
        let last = step + 1 == steps.len();
        let is_studio = studio_step && step == TOUR_STUDIO_STEP;
        let mut studio_more = false;
        let (glyph, title, body) = steps[step];
        let mut next = Some(step);
        let mut feedback = false;
        let w = theme::fit(ctx, 520.0);
        egui::Modal::new(egui::Id::new("przewodnik")).frame(theme::glass().inner_margin(egui::Margin::same(24))).show(ctx, |ui| {
            ui.set_width(w);
            ui.horizontal(|ui| {
                if step == 0 || last {
                    let logo = theme::logo(ctx);
                    ui.add(egui::Image::new((logo.id(), egui::vec2(56.0, 56.0))));
                } else {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(56.0, 56.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 27.0, theme::BRASS_DIM);
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(28.0), theme::BRASS);
                }
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(tf!("Krok {} z {}", step + 1, steps.len())).small().color(theme::paper_3()));
                    ui.add(egui::Label::new(RichText::new(tr(title)).size(22.0).strong()).wrap());
                });
            });
            ui.add_space(12.0);
            ui.add(egui::Label::new(RichText::new(tr(body)).size(15.0).color(theme::paper_2())).wrap());
            if is_studio {
                ui.add_space(12.0);
                if ui.add(egui::Button::new(theme::ic(theme::icon::CUBE, "Więcej o Studio")).min_size(egui::vec2(0.0, 34.0))).clicked() {
                    studio_more = true;
                }
            }
            // autor (powitanie) i wsparcie (koniec)
            if step == 0 || last {
                ui.add_space(12.0);
                theme::card(false).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(tr("Autor")).small().color(theme::paper_3()));
                    ui.label(RichText::new("Adam Rędzikowski").size(16.0).strong());
                    ui.horizontal_wrapped(|ui| {
                        if ui.link("redzikowski.com").clicked() {
                            crate::platform::open_url("https://redzikowski.com/portfolio/gran-3d");
                        }
                        ui.label(RichText::new("·  kontakt@redzikowski.com").color(theme::paper_3()));
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.add(theme::primary(&theme::ic(theme::icon::COFFEE, "Postaw kawę"))).clicked() {
                            crate::platform::open_url("https://buycoffee.to/adamredzikowski");
                        }
                        if ui.add(egui::Button::new("PayPal").min_size(egui::vec2(0.0, 34.0))).clicked() {
                            crate::platform::open_url("https://paypal.me/AdamRedzikowski");
                        }
                        if ui.add(egui::Button::new(theme::ic(theme::icon::BUG, "Zgłoś błąd lub sugestię")).min_size(egui::vec2(0.0, 34.0))).clicked() {
                            feedback = true;
                        }
                    });
                });
            }
            ui.add_space(18.0);
            ui.horizontal(|ui| {
                for i in 0..steps.len() {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::click());
                    ui.painter().circle_filled(r.center(), if i == step { 5.0 } else { 3.5 }, if i == step { theme::BRASS } else { theme::INK_4 });
                    if resp.clicked() {
                        next = Some(i);
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(theme::primary(if last { crate::i18n::tr("Zaczynamy") } else { crate::i18n::tr("Dalej") })).clicked() {
                        next = if last { None } else { Some(step + 1) };
                    }
                    if step > 0 && ui.button(tr("Wstecz")).clicked() {
                        next = Some(step - 1);
                    }
                    if !last && ui.button(tr("Pomiń")).clicked() {
                        next = None;
                    }
                });
            });
        });
        if studio_more {
            next = None;
            self.atlas.studio_intro = true;
        }
        self.tour = next;
        if feedback {
            self.feedback.open();
        }
        if next.is_none() && (!self.settings.tour_done || self.settings.welcome < WELCOME) {
            self.settings.tour_done = true;
            self.settings.welcome = WELCOME;
            let _ = self.settings.save();
        }
    }

    fn capture_frame(&mut self, ctx: &egui::Context) {
        let Some((path, at, after, sent)) = &mut self.capture else {
            return;
        };
        ctx.request_repaint_after(Duration::from_millis(100));
        if !*sent && at.elapsed().as_secs_f32() > *after {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            *sent = true;
        }
        let shot = ctx.input(|i| {
            i.events.iter().find_map(|e| {
                if let egui::Event::Screenshot { image, .. } = e {
                    Some(image.clone())
                } else {
                    None
                }
            })
        });
        if let Some(img) = shot {
            let [w, h] = img.size;
            let raw: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, raw) {
                if let Err(e) = buf.save(&*path) {
                    log::error!("zrzut: {e}");
                }
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl eframe::App for App {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, PREFS_KEY, &self.atlas.save_prefs());
    }

    /// Paski systemu (stan u góry, nawigacja u dołu) jako bezpieczny obszar egui: żadne okno,
    /// menu ani panel nie wchodzi pod nie, a pod spodem jest ciemne tło (`clear_color`).
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if !crate::platform::MOBILE {
            return;
        }
        let [it, ib] = crate::platform::insets();
        let ppp = ctx.pixels_per_point().max(0.1);
        raw_input.safe_area_insets = Some(egui::SafeAreaInsets(egui::epaint::MarginF32 { left: 0.0, right: 0.0, top: it / ppp, bottom: ib / ppp }));
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::INK_0.to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.capture_frame(ctx);
        self.system_events(ctx);
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Comma)) {
            self.open_settings(Page::General);
        }
        if self.last_gc.elapsed() > Duration::from_secs(120) {
            self.collect_garbage();
        }
        // ślad GPX upuszczony na okno
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        for p in dropped {
            if crate::formats::is_track_file(&p) {
                self.atlas.import_track(&p);
            } else {
                self.atlas.notify(crate::i18n::tr("GRAŃ wczytuje pliki GPX, KML i GeoJSON."));
            }
        }
        let r = std::mem::take(&mut self.atlas.requests);
        if r.open_settings {
            self.open_settings(Page::Data);
        }
        if r.open_preferences {
            self.open_settings(Page::General);
        }
        if r.check_updates {
            self.check_updates(true);
        }
        // skala interfejsu i wysoki kontrast z ustawień (zmieniane też skrótami i z palety)
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let scale = self.atlas.prefs.ui_scale.clamp(crate::ui::atlas::UI_SCALE_MIN, crate::ui::atlas::UI_SCALE_MAX);
        if (ctx.zoom_factor() - scale).abs() > 0.001 {
            ctx.set_zoom_factor(scale);
        }
        theme::set_high_contrast(ctx, self.atlas.prefs.high_contrast);
        crate::lidar::set_enabled(self.atlas.prefs.lidar == Some(true));
        // telefon: arkusz szczegółów od dołu zamiast panelu bocznego
        self.atlas.compact = theme::compact(ctx);
        // paski systemu są już odjęte od obszaru egui (`raw_input_hook`)
        self.atlas.safe_top = 0.0;
        self.atlas.safe_bottom = 0.0;
        let sh = ctx.screen_rect().height();
        let below = crate::ui::panels::STATUS_H + crate::ui::panels::TOOLBAR_H;
        // rozwinięty arkusz zajmuje cały ekran nad paskiem stanu i narzędziami (zakrywa górny pasek)
        let full_sheet = (sh - below).max(200.0);
        let max_sheet = (sh - crate::ui::panels::TOP_BAR_H - below - 8.0).max(200.0);
        self.atlas.sheet_h = if self.atlas.sheet_full { full_sheet } else { (sh * 0.46).max(240.0).min(max_sheet) };
        self.update_ui(ctx);

        self.top_bar(ctx);
        crate::ui::panels::bottom_toolbar(&mut self.atlas, ctx);
        crate::ui::panels::sidebar(&mut self.atlas, ctx);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::INK_0))
            .show(ctx, |ui| {
                self.atlas.view_ui(ui, frame);
            });
        crate::ui::panels::nav(&mut self.atlas, ctx);
        crate::ui::panels::record_hud(&mut self.atlas, ctx);
        crate::ui::panels::legend(&mut self.atlas, ctx);
        crate::ui::panels::profile_panel(&mut self.atlas, ctx);
        crate::ui::search::show(&mut self.atlas, ctx);
        crate::ui::palette::show(&mut self.atlas, ctx);
        crate::ui::panels::help(&mut self.atlas, ctx);
        crate::ui::panels::load_window(&mut self.atlas, ctx);
        self.settings_window(ctx);
        self.moving_overlay(ctx);
        self.feedback.show(ctx);
        self.tour_ui(ctx);
        self.phone_banner(ctx);
        self.offer_lidar();
        self.atlas.confirm_ui(ctx);
        crate::ui::panels::community_windows(&mut self.atlas, ctx);
        crate::ui::studio::window(&mut self.atlas, ctx);
        crate::ui::studio::intro(&mut self.atlas, ctx);
        if std::mem::take(&mut self.atlas.studio_contact) {
            let acc = self.atlas.points.account();
            let msg = crate::ui::studio::contact_message(acc);
            let email = if acc.logged_in() { acc.email() } else { String::new() };
            self.feedback.open_with(true, &msg, &email);
        }
        self.ask_ui(ctx);
    }
}

impl App {
    /// Zdarzenia systemu: pliki wybrane w oknie Androida, komunikaty, przycisk „wstecz”, wynik sprzątania.
    fn system_events(&mut self, ctx: &egui::Context) {
        crate::platform::poll();
        for e in crate::platform::drain() {
            match e {
                crate::platform::Event::Opened(p) => self.atlas.import_track(&p),
                crate::platform::Event::Photo(p) => self.atlas.points.prepare(p),
                crate::platform::Event::Message(m) => self.atlas.notify(m),
                crate::platform::Event::Link(l) => {
                    self.atlas.apply_link(&l);
                }
                crate::platform::Event::Capture => {
                    self.tour = None;
                    self.update = Update::Idle;
                    self.ask = None;
                }
                crate::platform::Event::LocationPermission(granted) => self.atlas.on_location_permission(granted),
            }
        }
        if crate::platform::MOBILE {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        if let Some(done) = &self.cleaning {
            let r = done.lock().unwrap().take();
            if let Some((n, freed)) = r {
                self.cleaning = None;
                self.atlas.notify(if n == 0 { crate::i18n::tr("Nie było czego sprzątać.").to_string() } else { tf!("Usunięto {} paczek danych, zwolniono {}.", n, fmt_bytes(freed)) });
            }
        }
        // „wstecz” (Android): okna pytań obsługują go same; dalej ustawienia, zgłoszenia, atlas
        if self.ask.is_some() || self.atlas.confirm.is_some() {
            return;
        }
        if !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::BrowserBack)) {
            return;
        }
        if egui::Popup::is_any_open(ctx) {
            // rozwinięte menu paska (warstwy, styl, pora dnia) zamyka się pierwsze
            egui::Popup::close_all(ctx);
        } else if self.settings_open.is_some() {
            self.settings_open = None;
        } else if self.feedback.is_open() {
            self.feedback.close();
        } else if self.tour.is_some() {
            self.tour = None;
        } else if !self.atlas.back(theme::compact(ctx)) {
            crate::platform::move_to_back();
        }
    }

    /// Baner „GRAŃ na Androidzie” z kodem QR (komputer), gdy nie ma innych okien.
    fn phone_banner(&mut self, ctx: &egui::Context) {
        let blocked = self.tour.is_some() || self.settings_open.is_some() || self.moving.is_some() || self.ask.is_some() || self.capture.is_some() || self.feedback.is_open() || self.atlas.confirm.is_some();
        let s = &mut self.settings;
        if crate::ui::phone::show(ctx, &mut s.android_banner, &mut s.android_banner_off, blocked) {
            let _ = s.save();
        }
    }

    /// Okno pytania programu i działanie po odpowiedzi.
    /// Pytanie o szczegółowy teren z LiDAR: raz, przy pierwszym oglądaniu Polski albo Czech z bliska
    /// (po przewodniku, gdy nie ma innych okien). Odpowiedź zostaje w ustawieniach mapy.
    fn offer_lidar(&mut self) {
        let a = &self.atlas;
        if a.prefs.lidar.is_some() || self.tour.is_some() || self.capture.is_some() || self.ask.is_some() || a.confirm.is_some() || self.settings_open.is_some() {
            return;
        }
        if !crate::lidar::covers(a.cam.lon, a.cam.lat) || a.cam.distance > 60_000.0 {
            return;
        }
        // pytanie zadane – „nie” zostaje zapamiętane także po zamknięciu okna albo programu
        self.atlas.prefs.lidar = Some(false);
        let ask = crate::ui::dialog::Ask::new(
            crate::i18n::tr("Bardziej szczegółowy teren"),
            crate::i18n::tr("Dla Polski i Czech są dostępne dokładniejsze modele terenu z lotniczego skanowania laserowego (LiDAR, GUGiK i ČÚZK): ok. 0,8 m zamiast 1,6 m na piksel – ostrzejsze żleby, progi skalne i ścieżki wcięte w stok. GRAŃ pobiera je tylko dla miejsc oglądanych z bliska i przelicza na tym urządzeniu; zajmują więcej miejsca w folderze danych. Słowacja nie udostępnia takiej usługi – tam teren zostaje bez zmian. Zmienisz to w Ustawieniach → Mapa."),
            &["Pobieraj szczegółowy teren", "Nie, dziękuję"],
        );
        self.atlas.ask(ask, |a| {
            a.prefs.lidar = Some(true);
            a.notify(crate::i18n::tr("Szczegółowy teren włączony – pobiera się, gdy oglądasz miejsca z bliska."));
        });
    }

    fn ask_ui(&mut self, ctx: &egui::Context) {
        let Some((ask, _)) = &self.ask else { return };
        let Some(i) = crate::ui::dialog::show(ctx, "program", ask) else { return };
        let (_, kind) = self.ask.take().unwrap();
        match (kind, i) {
            (AppAsk::Move(next), 0) => self.start_move(next),
            (AppAsk::Move(next), 1) => self.commit_settings(next),
            (AppAsk::Update(rel), 0) => self.start_update(rel),
            _ => {}
        }
    }
}

/// Przeniesienie zawartości folderu: zmiana nazwy na tym samym dysku, kopia + usunięcie między dyskami.
/// Sama ikona do kliknięcia, bez tła i ramki (np. X zamykający okno); pod palcem lekko jaśnieje.
fn bare_icon(ui: &mut egui::Ui, glyph: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::click());
    theme::focus_ring(ui, &resp, rect, 10.0);
    let color = if resp.hovered() || resp.is_pointer_button_down_on() { theme::PAPER } else { theme::paper_2() };
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(20.0), color);
    resp
}

/// Strona ustawień na telefonie: sama ikona, a otwarta strona – ikona z nazwą na podświetleniu.
fn page_tab(ui: &mut egui::Ui, glyph: &str, name: &str, on: bool) -> egui::Response {
    let font = egui::FontId::proportional(14.0);
    let text = on.then(|| ui.painter().layout_no_wrap(name.to_string(), font, theme::PAPER));
    let w = 44.0 + text.as_ref().map_or(0.0, |g| g.size().x + 12.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 44.0), egui::Sense::click());
    theme::focus_ring(ui, &resp, rect, 12.0);
    let p = ui.painter();
    if on {
        p.rect_filled(rect, 12.0, egui::Color32::from_rgba_unmultiplied(122, 176, 255, 40));
    } else if resp.hovered() {
        p.rect_filled(rect, 12.0, egui::Color32::from_white_alpha(16));
    }
    p.text(rect.left_center() + egui::vec2(22.0, 0.0), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(20.0), if on { theme::BRASS } else { theme::paper_2() });
    if let Some(g) = text {
        p.galley(egui::pos2(rect.left() + 42.0, rect.center().y - g.size().y / 2.0), g, theme::PAPER);
    }
    resp.on_hover_text(name)
}

fn move_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let target = to.join(e.file_name());
        if std::fs::rename(e.path(), &target).is_err() {
            copy_tree(&e.path(), &target)?;
            if e.file_type()?.is_dir() {
                std::fs::remove_dir_all(e.path())?;
            } else {
                std::fs::remove_file(e.path())?;
            }
        }
    }
    let _ = std::fs::remove_dir_all(from);
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            copy_tree(&e.path(), &to.join(e.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}
