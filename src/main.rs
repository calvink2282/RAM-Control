mod ads;
use eframe::egui;
use std::{cmp::Reverse, sync::mpsc::{self, Receiver}, time::{Duration, Instant}};
use sysinfo::{ProcessesToUpdate, System};
use winreg::{enums::HKEY_CURRENT_USER, RegKey};

#[derive(Clone)]
struct ProcRow { pid: u32, name: String, memory: u64, cpu: f32 }

struct RamControl {
    system: System, rows: Vec<ProcRow>, last_refresh: Instant, refresh_secs: f32,
    selected_pid: Option<u32>, status: String, autostart: bool,
    total: u64, used: u64, available: u64,
    ad_token: String, ad: Option<ads::AdCard>, ad_rx: Receiver<Option<ads::AdCard>>,
    ad_loading: bool, ad_impression_sent: bool, last_ad_fetch: Instant,
}

impl RamControl {
    fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            system: System::new_all(), rows: Vec::new(),
            last_refresh: Instant::now() - Duration::from_secs(5), refresh_secs: 2.0,
            selected_pid: None, status: "Готово. Выберите процесс для анализа.".into(),
            autostart: is_autostart_enabled(), total: 0, used: 0, available: 0,
            ad_token: load_ad_token(), ad: None, ad_rx: rx, ad_loading: false,
            ad_impression_sent: false, last_ad_fetch: Instant::now() - Duration::from_secs(360),
        };
        app.refresh();
        app.start_ad_fetch(tx);
        app
    }

    fn start_ad_fetch(&mut self, tx: mpsc::Sender<Option<ads::AdCard>>) {
        if self.ad_token.trim().is_empty() { return; }
        self.ad_loading = true;
        self.last_ad_fetch = Instant::now();
        let token = self.ad_token.trim().to_string();
        std::thread::spawn(move || { let _ = tx.send(ads::fetch(token)); });
    }

    fn refresh(&mut self) {
        self.system.refresh_memory();
        self.system.refresh_processes(ProcessesToUpdate::All, true);
        self.total = self.system.total_memory();
        self.used = self.system.used_memory();
        self.available = self.total.saturating_sub(self.used);
        let selected = self.selected_pid;
        self.rows = self.system.processes().iter().map(|(pid, p)| ProcRow {
            pid: pid.as_u32(), name: p.name().to_string_lossy().into_owned(),
            memory: p.memory(), cpu: p.cpu_usage(),
        }).collect();
        self.rows.sort_by_key(|p| Reverse(p.memory));
        if let Some(pid) = selected { if !self.rows.iter().any(|p| p.pid == pid) { self.selected_pid = None; } }
        self.last_refresh = Instant::now();
    }

    fn trim_selected(&mut self) {
        let Some(pid) = self.selected_pid else { self.status = "Сначала выберите процесс.".into(); return; };
        let Some(name) = self.rows.iter().find(|p| p.pid == pid).map(|p| p.name.clone()) else {
            self.status = "Процесс уже завершён или недоступен.".into(); self.selected_pid = None; return;
        };
        if is_protected_name(&name) { self.status = "Этот процесс защищён от очистки.".into(); return; }
        unsafe {
            use windows_sys::Win32::System::{ProcessStatus::EmptyWorkingSet, Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_SET_QUOTA}};
            let handle = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_SET_QUOTA, 0, pid);
            if handle.is_null() { self.status = format!("Не удалось открыть PID {pid}. Возможно, нужны права администратора."); return; }
            let ok = EmptyWorkingSet(handle);
            windows_sys::Win32::Foundation::CloseHandle(handle);
            self.status = if ok != 0 { format!("Рабочий набор PID {pid} очищен. Windows может вернуть страницы в память.") } else { format!("Windows отказала в очистке PID {pid}.") };
        }
        self.refresh();
    }

    fn toggle_autostart(&mut self, enabled: bool) {
        match set_autostart(enabled) {
            Ok(()) => { self.autostart = enabled; self.status = if enabled { "Автозапуск включён.".into() } else { "Автозапуск отключён.".into() }; }
            Err(e) => self.status = format!("Не удалось изменить автозапуск: {e}"),
        }
    }
}

fn is_protected_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["system", "registry", "smss.exe", "csrss.exe", "wininit.exe", "services.exe", "lsass.exe", "winlogon.exe", "svchost.exe", "fontdrvhost.exe", "dwm.exe"].iter().any(|x| n == *x)
}
fn is_autostart_enabled() -> bool {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run").and_then(|k| k.get_value::<String, _>("RAMControl")).is_ok()
}
fn set_autostart(enabled: bool) -> Result<(), Box<dyn std::error::Error>> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")?;
    if enabled { let exe = std::env::current_exe()?; key.set_value("RAMControl", &format!("\\"{}\\"", exe.display()))?; }
    else { let _ = key.delete_value("RAMControl"); }
    Ok(())
}
fn load_ad_token() -> String {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\RAMControl").and_then(|k| k.get_value("AdviverseToken")).unwrap_or_else(|_| "tk_87eaad012f0c004b5e".to_string())
}
fn save_ad_token(token: &str) -> Result<(), Box<dyn std::error::Error>> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey("Software\\RAMControl")?;
    if token.trim().is_empty() { let _ = key.delete_value("AdviverseToken"); }
    else { key.set_value("AdviverseToken", &token.trim())?; }
    Ok(())
}
fn fmt_gib(bytes: u64) -> String { format!("{:.2} ГБ", bytes as f64 / 1024.0 / 1024.0 / 1024.0) }

impl eframe::App for RamControl {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.last_refresh.elapsed() >= Duration::from_secs_f32(self.refresh_secs.max(1.0)) { self.refresh(); }
        if let Ok(ad) = self.ad_rx.try_recv() {
            self.ad = ad; self.ad_loading = false; self.ad_impression_sent = false;
            if self.ad.is_none() && !self.ad_token.is_empty() { self.status = "Реклама не получена: no-fill или нет соединения.".into(); }
        }
        if !self.ad_token.is_empty() && !self.ad_loading && self.last_ad_fetch.elapsed() > Duration::from_secs(300) {
            let (tx, rx) = mpsc::channel(); self.ad_rx = rx; self.start_ad_fetch(tx);
        }

        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("RAM Control"); ui.separator(); ui.label("Windows 11 • Rust • полуавтоматический режим");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { if ui.button("Обновить").clicked() { self.refresh(); } });
            });
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                metric(ui, "Всего RAM", fmt_gib(self.total)); metric(ui, "Используется", fmt_gib(self.used));
                metric(ui, "Свободно*", fmt_gib(self.available));
                metric(ui, "Загрузка", format!("{:.1}%", if self.total > 0 { self.used as f64 * 100.0 / self.total as f64 } else { 0.0 }));
            });
            ui.label(egui::RichText::new("* Свободно = общая память минус используемая; показатели Windows могут отличаться от Диспетчера задач.").small().weak());
            ui.add_space(10.0);
            ui.horizontal(|ui| { ui.heading("Процессы"); ui.label(egui::RichText::new(format!("Найдено: {}", self.rows.len())).weak()); });
            ui.label("Список отсортирован по потреблению RAM. Выберите процесс, чтобы очистить его рабочий набор.");
            egui::ScrollArea::vertical().max_height(370.0).show(ui, |ui| {
                egui::Grid::new("process_grid").striped(true).num_columns(4).show(ui, |ui| {
                    ui.strong("PID"); ui.strong("Процесс"); ui.strong("RAM"); ui.strong("CPU"); ui.end_row();
                    for p in &self.rows {
                        let protected = is_protected_name(&p.name);
                        if ui.selectable_label(self.selected_pid == Some(p.pid), p.pid.to_string()).clicked() { self.selected_pid = Some(p.pid); }
                        ui.label(if protected { format!("🔒 {}", p.name) } else { p.name.clone() });
                        ui.label(fmt_gib(p.memory)); ui.label(format!("{:.1}%", p.cpu)); ui.end_row();
                    }
                });
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let selected_name = self.selected_pid.and_then(|id| self.rows.iter().find(|p| p.pid == id).map(|p| p.name.clone()));
                ui.label(format!("Выбрано: {}", selected_name.unwrap_or_else(|| "нет".into())));
                if ui.button("Очистить рабочий набор").clicked() { self.trim_selected(); }
                let mut desired = self.autostart;
                if ui.checkbox(&mut desired, "Автозапуск с Windows").changed() { self.toggle_autostart(desired); }
            });
            ui.separator();
            ui.label(egui::RichText::new(&self.status).color(egui::Color32::LIGHT_BLUE));
            ui.label(egui::RichText::new("Безопасность: приложение не завершает процессы. Очистка рабочего набора не гарантирует постоянного освобождения RAM — Windows может вернуть страницы в память.").small().weak());

            ui.add_space(6.0); ui.separator();
            ui.horizontal(|ui| { ui.strong("Монетизация"); ui.label(egui::RichText::new("Реклама Adviverse").small().weak()); });
            ui.horizontal(|ui| {
                ui.label("Serve token:");
                ui.add(egui::TextEdit::singleline(&mut self.ad_token).password(true).desired_width(250.0).hint_text("tk_… / ts_…"));
                if ui.button("Сохранить и загрузить").clicked() {
                    match save_ad_token(&self.ad_token) {
                        Ok(()) => {
                            self.ad = None; self.ad_impression_sent = false; self.ad_loading = false;
                            let (tx, rx) = mpsc::channel(); self.ad_rx = rx; self.start_ad_fetch(tx);
                            self.status = "Токен сохранён. Запрашиваем рекламное объявление.".into();
                        }
                        Err(e) => self.status = format!("Не удалось сохранить токен: {e}"),
                    }
                }
            });
            if let Some(ad) = &self.ad {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| { ui.strong(format!("[{}]", ad.label)); if !ad.brand.is_empty() { ui.strong(&ad.brand); } });
                    ui.label(&ad.text);
                    if !ad.body.is_empty() { ui.label(&ad.body); }
                    let clicked = if !ad.cta.is_empty() { ui.button(&ad.cta).clicked() } else { ui.button("Подробнее").clicked() };
                    if clicked { ads::click(&ad.url); }
                    if !self.ad_impression_sent && !ad.impression_url.is_empty() && ctx.input(|i| i.focused) {
                        ads::impression(&ad.impression_url); self.ad_impression_sent = true;
                    }
                });
            } else if self.ad_loading { ui.label("Загружаем рекламное объявление…"); }
            else { ui.label("Введите токен издателя Adviverse для показа рекламы. Без токена приложение работает без рекламы."); }
            if ui.small_button("Открыть кабинет Adviverse").clicked() { let _ = open::that("https://adviverse.com/en/publisher/properties"); }
        });
        ctx.request_repaint_after(Duration::from_millis(500));
    }
}
fn metric(ui: &mut egui::Ui, label: &str, value: String) {
    egui::Frame::group(ui.style()).show(ui, |ui| { ui.set_min_width(115.0); ui.label(egui::RichText::new(label).small().weak()); ui.heading(value); });
}
fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([1000.0, 720.0]).with_min_inner_size([760.0, 520.0]).with_title("RAM Control"), ..Default::default() };
    eframe::run_native("RAM Control", options, Box::new(|cc| { cc.egui_ctx.set_visuals(egui::Visuals::dark()); Ok(Box::new(RamControl::new())) }))
}
