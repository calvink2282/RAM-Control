use eframe::egui;
use std::{cmp::Reverse, time::{Duration, Instant}};
use sysinfo::{ProcessesToUpdate, System};
use winreg::{enums::HKEY_CURRENT_USER, RegKey};

#[derive(Clone)]
struct ProcRow {
    pid: u32,
    name: String,
    memory: u64,
    cpu: f32,
}

struct RamControl {
    system: System,
    rows: Vec<ProcRow>,
    last_refresh: Instant,
    refresh_secs: f32,
    selected_pid: Option<u32>,
    status: String,
    autostart: bool,
    total: u64,
    used: u64,
    available: u64,
}

impl RamControl {
    fn new() -> Self {
        let mut app = Self {
            system: System::new_all(),
            rows: Vec::new(),
            last_refresh: Instant::now() - Duration::from_secs(5),
            refresh_secs: 2.0,
            selected_pid: None,
            status: "Готово. Выберите процесс для анализа.".into(),
            autostart: is_autostart_enabled(),
            total: 0,
            used: 0,
            available: 0,
        };
        app.refresh();
        app
    }

    fn refresh(&mut self) {
        self.system.refresh_memory();
        self.system.refresh_processes(ProcessesToUpdate::All, true);
        self.total = self.system.total_memory();
        self.used = self.system.used_memory();
        self.available = self.total.saturating_sub(self.used);
        let selected = self.selected_pid;
        self.rows = self.system.processes().iter().map(|(pid, p)| ProcRow {
            pid: pid.as_u32(),
            name: p.name().to_string_lossy().into_owned(),
            memory: p.memory(),
            cpu: p.cpu_usage(),
        }).collect();
        self.rows.sort_by_key(|p| Reverse(p.memory));
        if let Some(pid) = selected {
            if !self.rows.iter().any(|p| p.pid == pid) {
                self.selected_pid = None;
            }
        }
        self.last_refresh = Instant::now();
    }

    fn trim_selected(&mut self) {
        let Some(pid) = self.selected_pid else {
            self.status = "Сначала выберите процесс.".into();
            return;
        };
        let Some(name) = self.rows.iter().find(|p| p.pid == pid).map(|p| p.name.clone()) else {
            self.status = "Процесс уже завершён или недоступен.".into();
            self.selected_pid = None;
            return;
        };
        if is_protected_name(&name) {
            self.status = "Этот процесс защищён от очистки.".into();
            return;
        }
        unsafe {
            use windows_sys::Win32::System::{
                ProcessStatus::EmptyWorkingSet,
                Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_SET_QUOTA},
            };
            let handle = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_SET_QUOTA, 0, pid);
            if handle.is_null() {
                self.status = format!("Не удалось открыть PID {pid}. Возможно, нужны права администратора.");
                return;
            }
            let ok = EmptyWorkingSet(handle);
            windows_sys::Win32::Foundation::CloseHandle(handle);
            self.status = if ok != 0 {
                format!("Рабочий набор PID {pid} очищен. Windows может вернуть страницы в память.")
            } else {
                format!("Windows отказала в очистке PID {pid}.")
            };
        }
        self.refresh();
    }

    fn toggle_autostart(&mut self, enabled: bool) {
        match set_autostart(enabled) {
            Ok(()) => {
                self.autostart = enabled;
                self.status = if enabled { "Автозапуск включён.".into() } else { "Автозапуск отключён.".into() };
            }
            Err(e) => self.status = format!("Не удалось изменить автозапуск: {e}"),
        }
    }
}

fn is_protected_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["system", "registry", "smss.exe", "csrss.exe", "wininit.exe",
     "services.exe", "lsass.exe", "winlogon.exe", "svchost.exe",
     "fontdrvhost.exe", "dwm.exe"]
        .iter().any(|x| n == *x)
}

fn is_autostart_enabled() -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    hkcu.open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
        .and_then(|key| key.get_value::<String, _>("RAMControl"))
        .is_ok()
}

fn set_autostart(enabled: bool) -> Result<(), Box<dyn std::error::Error>> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu.create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")?;
    if enabled {
        let exe = std::env::current_exe()?;
        key.set_value("RAMControl", &format!("\"{}\"", exe.display()))?;
    } else {
        let _ = key.delete_value("RAMControl");
    }
    Ok(())
}

fn fmt_gib(bytes: u64) -> String {
    format!("{:.2} ГБ", bytes as f64 / 1024.0 / 1024.0 / 1024.0)
}

impl eframe::App for RamControl {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.last_refresh.elapsed() >= Duration::from_secs_f32(self.refresh_secs.max(1.0)) {
            self.refresh();
        }
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("RAM Control");
                ui.separator();
                ui.label("Windows 11 • Rust • полуавтоматический режим");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Обновить").clicked() { self.refresh(); }
                });
            });
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                metric(ui, "Всего RAM", fmt_gib(self.total));
                metric(ui, "Используется", fmt_gib(self.used));
                metric(ui, "Свободно*", fmt_gib(self.available));
                metric(ui, "Загрузка", format!("{:.1}%", if self.total > 0 { self.used as f64 * 100.0 / self.total as f64 } else { 0.0 }));
            });
            ui.label(egui::RichText::new("* Свободно = общая память минус используемая; показатели Windows могут отличаться от Диспетчера задач.").small().weak());
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.heading("Процессы");
                ui.label(egui::RichText::new(format!("Найдено: {}", self.rows.len())).weak());
            });
            ui.label("Список отсортирован по потреблению RAM. Выберите процесс, чтобы очистить его рабочий набор.");
            egui::ScrollArea::vertical().max_height(430.0).show(ui, |ui| {
                egui::Grid::new("process_grid").striped(true).num_columns(4).show(ui, |ui| {
                    ui.strong("PID"); ui.strong("Процесс"); ui.strong("RAM"); ui.strong("CPU"); ui.end_row();
                    for p in &self.rows {
                        let protected = is_protected_name(&p.name);
                        let response = ui.selectable_label(self.selected_pid == Some(p.pid), p.pid.to_string());
                        if response.clicked() { self.selected_pid = Some(p.pid); }
                        ui.label(if protected { format!("🔒 {}", p.name) } else { p.name.clone() });
                        ui.label(fmt_gib(p.memory));
                        ui.label(format!("{:.1}%", p.cpu));
                        ui.end_row();
                    }
                });
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let selected_name = self.selected_pid.and_then(|id| self.rows.iter().find(|p| p.pid == id).map(|p| p.name.clone()));
                ui.label(format!("Выбрано: {}", selected_name.unwrap_or_else(|| "нет".into())));
                if ui.button("Очистить рабочий набор").clicked() { self.trim_selected(); }
                let mut desired = self.autostart;
                if ui.checkbox(&mut desired, "Автозапуск с Windows").changed() {
                    self.toggle_autostart(desired);
                }
            });
            ui.separator();
            ui.label(egui::RichText::new(&self.status).color(egui::Color32::LIGHT_BLUE));
            ui.label(egui::RichText::new("Безопасность: приложение не завершает процессы. Очистка рабочего набора не гарантирует постоянного освобождения RAM — Windows может вернуть страницы в память.").small().weak());
        });
        ctx.request_repaint_after(Duration::from_millis(500));
    }
}

fn metric(ui: &mut egui::Ui, label: &str, value: String) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_min_width(115.0);
        ui.label(egui::RichText::new(label).small().weak());
        ui.heading(value);
    });
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1000.0, 720.0])
            .with_min_inner_size([760.0, 520.0])
            .with_title("RAM Control"),
        ..Default::default()
    };
    eframe::run_native("RAM Control", options, Box::new(|cc| {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        Ok(Box::new(RamControl::new()))
    }))
}
