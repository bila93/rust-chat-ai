use base64::{engine::general_purpose, Engine as _};
use eframe::egui;
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;

const API_KEY_FILE: &str = "api_key.txt";

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([700.0, 560.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Aplikasi Chat AI",
        options,
        Box::new(|_cc| Ok(Box::new(ChatApp::default()))),
    )
}

struct ChatApp {
    api_key: String,
    temp_api_key: String,
    show_settings: bool,
    status_message: String,

    chat_input: String,
    attached_file: Option<PathBuf>, // Menyimpan lokasi file gambar/video yang dilampirkan
    chat_history: Vec<(String, String)>,

    // Saluran komunikasi untuk request AI di background thread
    is_loading: bool,
    tx: Sender<Result<String, String>>,
    rx: Receiver<Result<String, String>>,
}

impl Default for ChatApp {
    fn default() -> Self {
        let loaded_key = load_api_key_from_file(API_KEY_FILE);
        let open_settings_initially = loaded_key.is_empty();
        let (tx, rx) = channel();

        Self {
            api_key: loaded_key.clone(),
            temp_api_key: loaded_key,
            show_settings: open_settings_initially,
            status_message: if open_settings_initially {
                "API Key belum ditemukan. Silakan masukkan API Key Anda.".to_string()
            } else {
                "API Key berhasil dimuat dari file lokal.".to_string()
            },
            chat_input: String::new(),
            attached_file: None,
            chat_history: vec![(
                "AI".to_string(),
                "Halo! Ketik pesan atau lampirkan gambar/video menggunakan tombol 📎 di kiri bawah.".to_string(),
            )],
            is_loading: false,
            tx,
            rx,
        }
    }
}

fn load_api_key_from_file(path: &str) -> String {
    if Path::new(path).exists() {
        fs::read_to_string(path).unwrap_or_default().trim().to_string()
    } else {
        String::new()
    }
}

fn save_api_key_to_file(path: &str, key: &str) -> Result<(), std::io::Error> {
    fs::write(path, key.trim())
}

/// Menentukan tipe MIME berdasarkan ekstensi file
fn get_mime_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "webm" => "video/webm",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// Mengirim teks & lampiran (opsional) ke Google Gemini API
fn send_to_gemini(
    api_key: String,
    prompt: String,
    file_path: Option<PathBuf>,
    tx: Sender<Result<String, String>>,
) {
    thread::spawn(move || {
        let client = reqwest::blocking::Client::new();
        let url = format!(
            "https://googleapis.com{}",
            api_key
        );

        let mut parts = Vec::new();

        // Jika ada lampiran file, baca dan encode ke Base64
        if let Some(path) = file_path {
            match fs::read(&path) {
                Ok(bytes) => {
                    let b64 = general_purpose::STANDARD.encode(&bytes);
                    let mime = get_mime_type(&path);
                    parts.push(json!({
                        "inline_data": {
                            "mime_type": mime,
                            "data": b64
                        }
                    }));
                }
                Err(e) => {
                    let _ = tx.send(Err(format!("Gagal membaca file lampiran: {}", e)));
                    return;
                }
            }
        }

        // Tambahkan teks pertanyaan pengguna
        if !prompt.is_empty() {
            parts.push(json!({ "text": prompt }));
        } else {
            parts.push(json!({ "text": "Jelaskan isi file yang dilampirkan ini." }));
        }

        let body = json!({
            "contents": [{
                "parts": parts
            }]
        });

        match client.post(&url).json(&body).send() {
            Ok(resp) => match resp.json::<serde_json::Value>() {
                Ok(json_resp) => {
                    if let Some(text) = json_resp["candidates"][0]["content"]["parts"][0]["text"].as_str() {
                        let _ = tx.send(Ok(text.to_string()));
                    } else if let Some(err_msg) = json_resp["error"]["message"].as_str() {
                        let _ = tx.send(Err(format!("API Error: {}", err_msg)));
                    } else {
                        let _ = tx.send(Err(format!("Respons tidak dikenali: {}", json_resp)));
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(format!("Gagal membaca JSON balasan: {}", e)));
                }
            },
            Err(e) => {
                let _ = tx.send(Err(format!("Gagal terhubung ke server AI: {}", e)));
            }
        }
    });
}

impl eframe::App for ChatApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Cek apakah ada balasan dari thread AI
        if let Ok(result) = self.rx.try_recv() {
            self.is_loading = false;
            match result {
                Ok(reply) => self.chat_history.push(("AI".to_string(), reply)),
                Err(err) => self.chat_history.push(("Error".to_string(), err)),
            }
        }

        // Pastikan UI tetap refresh selama loading berlangsung
        if self.is_loading {
            ctx.request_repaint();
        }

        // 1. TOP PANEL (Header & Tombol Settings)
        egui::TopBottomPanel::top("top_panel").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.heading("🤖 Chat AI");

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("⚙ Settings").clicked() {
                        self.temp_api_key = self.api_key.clone();
                        self.status_message.clear();
                        self.show_settings = !self.show_settings;
                    }

                    if self.api_key.is_empty() {
                        ui.colored_label(egui::Color32::RED, "⚠ API Key Kosong");
                    } else {
                        ui.colored_label(egui::Color32::GREEN, "✔ API Key Aktif");
                    }
                });
            });
            ui.add_space(4.0);
        });

        // 2. WINDOW SETTINGS
        if self.show_settings {
            egui::Window::new("Pengaturan API Key")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("Masukkan Google Gemini API Key Anda (disimpan ke api_key.txt):");
                    ui.add_space(5.0);

                    ui.add(
                        egui::TextEdit::singleline(&mut self.temp_api_key)
                            .password(true)
                            .hint_text("AIzaSy...")
                            .desired_width(320.0),
                    );

                    ui.add_space(10.0);

                    ui.horizontal(|ui| {
                        if ui.button("💾 Simpan API Key").clicked() {
                            match save_api_key_to_file(API_KEY_FILE, &self.temp_api_key) {
                                Ok(_) => {
                                    self.api_key = self.temp_api_key.trim().to_string();
                                    self.status_message = "API Key berhasil disimpan!".to_string();
                                }
                                Err(e) => {
                                    self.status_message = format!("Gagal menyimpan: {}", e);
                                }
                            }
                        }

                        if ui.button("Tutup").clicked() {
                            self.show_settings = false;
                        }
                    });

                    if !self.status_message.is_empty() {
                        ui.add_space(5.0);
                        ui.label(&self.status_message);
                    }
                });
        }

        // 3. BOTTOM PANEL (Tombol Upload Kiri + Chat Box Multiline + Tombol Kirim)
        egui::TopBottomPanel::bottom("bottom_panel").show(ctx, |ui| {
            ui.add_space(6.0);

            // Menampilkan badge nama file jika ada gambar/video yang dilampirkan
            if let Some(path) = &self.attached_file.clone() {
                ui.horizontal(|ui| {
                    let file_name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("File terlampir");
                    ui.colored_label(egui::Color32::YELLOW, format!("📎 Lampiran: {}", file_name));
                    if ui.small_button("❌ Batal").clicked() {
                        self.attached_file = None;
                    }
                });
                ui.add_space(4.0);
            }

            let input_enabled = !self.api_key.is_empty() && !self.is_loading;

            ui.horizontal(|ui| {
                // TOMBOL UPLOAD DI SEBELAH KIRI CHAT BOX
                let upload_btn = ui
                    .add_enabled(input_enabled, egui::Button::new("📎").min_size(egui::vec2(32.0, 32.0)))
                    .on_hover_text("Lampirkan Gambar atau Video");

                if upload_btn.clicked() {
                    if let Some(file) = rfd::FileDialog::new()
                        .add_filter("Media (Gambar & Video)", &["png", "jpg", "jpeg", "webp", "gif", "mp4", "mov", "avi", "webm"])
                        .add_filter("Semua File", &["*"])
                        .pick_file()
                    {
                        self.attached_file = Some(file);
                    }
                }

                // Deteksi tombol Enter vs Shift+Enter sebelum TextEdit menangkap Enter
                let enter_without_shift = ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);

                // CHAT BOX MULTI-BARIS (Otomatis melebar ke atas hingga maksimal 5 baris)
                let text_box_width = ui.available_width() - 75.0;
                egui::ScrollArea::vertical()
                    .max_height(110.0)
                    .show(ui, |ui| {
                        let text_edit = egui::TextEdit::multiline(&mut self.chat_input)
                            .desired_rows(2) // Tinggi awal 2 baris
                            .desired_width(text_box_width)
                            .hint_text(if !self.api_key.is_empty() {
                                "Ketik pesan... (Enter untuk kirim, Shift+Enter untuk baris baru)"
                            } else {
                                "Harap isi API Key di Settings terlebih dahulu..."
                            });

                        let response = ui.add_enabled(input_enabled, text_edit);

                        // Jika Enter ditekan tanpa Shift saat kotak chat aktif, hapus newline bawaan dan kirim
                        if response.has_focus() && enter_without_shift {
                            if self.chat_input.ends_with('\n') {
                                self.chat_input.pop();
                            }
                            if self.chat_input.ends_with('\r') {
                                self.chat_input.pop();
                            }
                            self.trigger_send();
                        }
                    });

                // TOMBOL KIRIM DI SEBELAH KANAN
                let send_btn = ui.add_enabled(
                    input_enabled,
                    egui::Button::new(if self.is_loading { "..." } else { "Kirim" })
                        .min_size(egui::vec2(65.0, 32.0)),
                );

                if send_btn.clicked() {
                    self.trigger_send();
                }
            });

            ui.add_space(6.0);
        });

        // 4. CENTRAL PANEL (Riwayat Chat)
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false; 2])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for (sender, message) in &self.chat_history {
                        ui.horizontal_wrapped(|ui| {
                            let color = match sender.as_str() {
                                "Anda" => egui::Color32::LIGHT_BLUE,
                                "Error" => egui::Color32::LIGHT_RED,
                                _ => egui::Color32::LIGHT_GREEN,
                            };
                            ui.colored_label(color, format!("{}: ", sender));
                            ui.label(message);
                        });
                        ui.add_space(8.0);
                    }

                    if self.is_loading {
                        ui.colored_label(egui::Color32::GRAY, "AI sedang berpikir / memproses file...");
                    }
                });
        });
    }
}

impl ChatApp {
    fn trigger_send(&mut self) {
        let text = self.chat_input.trim().to_string();
        if text.is_empty() && self.attached_file.is_none() {
            return;
        }

        // Format pesan pengguna yang tampil di layar
        let display_msg = if let Some(ref path) = self.attached_file {
            let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
            if text.is_empty() {
                format!("[📎 {}]", fname)
            } else {
                format!("[📎 {}]\n{}", fname, text)
            }
        } else {
            text.clone()
        };

        self.chat_history.push(("Anda".to_string(), display_msg));
        self.is_loading = true;

        let file_to_send = self.attached_file.take();
        self.chat_input.clear();

        // Kirim ke API Gemini di thread terpisah
        send_to_gemini(self.api_key.clone(), text, file_to_send, self.tx.clone());
    }
}
