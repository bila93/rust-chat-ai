use eframe::egui;
use std::fs;
use std::path::Path;

const API_KEY_FILE: &str = "api_key.txt";

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([600.0, 500.0]),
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
    temp_api_key: String,      // Menyimpan input sementara saat mengedit di Settings
    show_settings: bool,       // Status apakah window Settings sedang terbuka
    status_message: String,    // Notifikasi status (berhasil/gagal simpan)
    chat_input: String,
    chat_history: Vec<(String, String)>, // (Pengirim, Pesan)
}

impl Default for ChatApp {
    fn default() -> Self {
        // Coba baca API key dari file lokal saat aplikasi dimulai
        let loaded_key = load_api_key_from_file(API_KEY_FILE);
        
        // Jika file tidak ada atau kosong, otomatis buka menu settings agar user mengisinya
        let open_settings_initially = loaded_key.is_empty();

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
            chat_history: vec![(
                "AI".to_string(),
                "Halo! Ada yang bisa saya bantu hari ini?".to_string(),
            )],
        }
    }
}

/// Fungsi helper untuk membaca file txt lokal
fn load_api_key_from_file(path: &str) -> String {
    if Path::new(path).exists() {
        fs::read_to_string(path)
            .unwrap_or_default()
            .trim()
            .to_string()
    } else {
        String::new()
    }
}

/// Fungsi helper untuk menyimpan API key ke file txt lokal
fn save_api_key_to_file(path: &str, key: &str) -> Result<(), std::io::Error> {
    fs::write(path, key.trim())
}

impl eframe::App for ChatApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 1. TOP PANEL (Header & Tombol Settings)
        egui::TopBottomPanel::top("top_panel").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("🤖 Chat AI");
                
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("⚙ Settings").clicked() {
                        // Salin API key aktif ke input sementara sebelum membuka modal
                        self.temp_api_key = self.api_key.clone();
                        self.status_message.clear();
                        self.show_settings = !self.show_settings;
                    }

                    // Indikator status API Key
                    if self.api_key.is_empty() {
                        ui.colored_label(egui::Color32::RED, "⚠ API Key Kosong");
                    } else {
                        ui.colored_label(egui::Color32::GREEN, "✔ API Key Aktif");
                    }
                });
            });
        });

        // 2. WINDOW SETTINGS (Pop-up untuk Ubah API Key)
        if self.show_settings {
            egui::Window::new("Pengaturan API Key")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("Masukkan API Key Anda (akan disimpan ke api_key.txt):");
                    ui.add_space(5.0);

                    // Input text dengan mode password (tersembunyi)
                    ui.add(
                        egui::TextEdit::singleline(&mut self.temp_api_key)
                            .password(true)
                            .hint_text("sk-...")
                            .desired_width(300.0),
                    );

                    ui.add_space(10.0);

                    ui.horizontal(|ui| {
                        // Tombol Simpan / Ubah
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

        // 3. BOTTOM PANEL (Area Input Chat)
        egui::TopBottomPanel::bottom("bottom_panel").show(ctx, |ui| {
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                let input_enabled = !self.api_key.is_empty();
                
                let text_edit = egui::TextEdit::singleline(&mut self.chat_input)
                    .hint_text(if input_enabled {
                        "Ketik pesan Anda di sini..."
                    } else {
                        "Harap isi API Key di Settings terlebih dahulu..."
                    })
                    .desired_width(ui.available_width() - 70.0);

                let response = ui.add_enabled(input_enabled, text_edit);

                // Kirim pesan jika tombol diklik atau menekan Enter
                let enter_pressed = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.add_enabled(input_enabled, egui::Button::new("Kirim")).clicked() || enter_pressed)
                    && !self.chat_input.trim().is_empty()
                {
                    let user_msg = self.chat_input.trim().to_string();
                    self.chat_history.push(("Anda".to_string(), user_msg.clone()));
                    
                    // Simulasi balasan AI (Ganti bagian ini dengan request HTTP ke API AI Anda)
                    let ai_reply = format!(
                        "Menerima pesan: '{}'\n(Menggunakan API Key berakhiran: ...{})",
                        user_msg,
                        self.api_key.chars().rev().take(4).collect::<String>().chars().rev().collect::<String>()
                    );
                    self.chat_history.push(("AI".to_string(), ai_reply));

                    self.chat_input.clear();
                    response.request_focus();
                }
            });
            ui.add_space(5.0);
        });

        // 4. CENTRAL PANEL (Riwayat Chat)
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false; 2])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for (sender, message) in &self.chat_history {
                        ui.horizontal_wrapped(|ui| {
                            let color = if sender == "Anda" {
                                egui::Color32::LIGHT_BLUE
                            } else {
                                egui::Color32::LIGHT_GREEN
                            };
                            ui.colored_label(color, format!("{}: ", sender));
                            ui.label(message);
                        });
                        ui.add_space(6.0);
                    }
                });
        });
    }
}
