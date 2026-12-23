#![windows_subsystem = "windows"]

use arboard::Clipboard;
use base64::{engine::general_purpose, Engine as _};
use eframe::egui;
use image::{ImageBuffer, RgbaImage};
use serde_json::json;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;

const API_KEY_FILE: &str = "api_key.txt";

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([720.0, 560.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Aplikasi Chat AI",
        options,
        Box::new(|_cc| Ok(Box::new(ChatApp::default()))),
    )
}

enum Attachment {
    File(PathBuf),
    ClipboardPng { name: String, bytes: Vec<u8> },
}

impl Attachment {
    fn display_name(&self) -> String {
        match self {
            Attachment::File(path) => path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("File")
                .to_string(),
            Attachment::ClipboardPng { name, .. } => name.clone(),
        }
    }
}

struct ChatApp {
    api_key: String,
    temp_api_key: String,
    show_settings: bool,
    status_message: String,

    chat_input: String,
    attachment: Option<Attachment>,
    chat_history: Vec<(String, String)>,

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
            attachment: None,
            chat_history: vec![(
                "AI".to_string(),
                "Halo! Ketik pesan, lampirkan file (📎), atau tekan Ctrl+V untuk menempel gambar hasil crop."
                    .to_string(),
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

fn try_get_clipboard_image() -> Option<Attachment> {
    let mut clipboard = Clipboard::new().ok()?;
    let img_data = clipboard.get_image().ok()?;

    let rgba: RgbaImage = ImageBuffer::from_raw(
        img_data.width as u32,
        img_data.height as u32,
        img_data.bytes.into_owned(),
    )?;

    let mut png_bytes = Vec::new();
    rgba.write_to(&mut Cursor::new(&mut png_bytes), image::ImageFormat::Png)
        .ok()?;

    Some(Attachment::ClipboardPng {
        name: format!("Gambar_Crop_{}x{}.png", img_data.width, img_data.height),
        bytes: png_bytes,
    })
}

fn send_to_gemini(
    api_key: String,
    prompt: String,
    attachment: Option<Attachment>,
    tx: Sender<Result<String, String>>,
) {
    thread::spawn(move || {
        let client = reqwest::blocking::Client::new();
        let url = concat!(
            "https://",
            "generativelanguage",
            ".googleapis.com",
            "/v1beta/models/gemini-3.5-flash-lite:generateContent"
        );

        let mut parts = Vec::new();

        if let Some(att) = attachment {
            match att {
                Attachment::File(path) => match fs::read(&path) {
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
                },
                Attachment::ClipboardPng { bytes, .. } => {
                    let b64 = general_purpose::STANDARD.encode(&bytes);
                    parts.push(json!({
                        "inline_data": {
                            "mime_type": "image/png",
                            "data": b64
                        }
                    }));
                }
            }
        }

        if !prompt.is_empty() {
            parts.push(json!({ "text": prompt }));
        } else {
            parts.push(json!({ "text": "Jelaskan isi gambar/file yang dilampirkan ini." }));
        }

        let body = json!({
            "contents": [{
                "parts": parts
            }]
        });

        let response = client
            .post(url)
            .header("x-goog-api-key", api_key)
            .header("Content-Type", "application/json")
            .json(&body)
            .send();

        match response {
            Ok(resp) => {
                let status = resp.status();
                let raw_text = resp.text().unwrap_or_default();

                match serde_json::from_str::<serde_json::Value>(&raw_text) {
                    Ok(json_resp) => {
                        if let Some(text) =
                            json_resp["candidates"][0]["content"]["parts"][0]["text"].as_str()
                        {
                            let _ = tx.send(Ok(text.to_string()));
                        } else if let Some(err_msg) = json_resp["error"]["message"].as_str() {
                            let _ = tx.send(Err(format!("API Error ({}): {}", status, err_msg)));
                        } else {
                            let _ = tx.send(Err(format!("Respons tidak dikenali: {}", raw_text)));
                        }
                    }
                    Err(e) => {
                        let preview: String = raw_text.chars().take(150).collect();
                        let _ = tx.send(Err(format!(
                            "Gagal baca JSON (HTTP {}): {} | Isi: {}",
                            status, e, preview
                        )));
                    }
                }
            }
            Err(e) => {
                let _ = tx.send(Err(format!("Gagal terhubung ke server AI: {}", e)));
            }
        }
    });
}

impl eframe::App for ChatApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Ok(result) = self.rx.try_recv() {
            self.is_loading = false;
            match result {
                Ok(reply) => self.chat_history.push(("AI".to_string(), reply)),
                Err(err) => self.chat_history.push(("Error".to_string(), err)),
            }
        }

        if self.is_loading {
            ctx.request_repaint();
        }

        let paste_pressed = ctx.input(|i| {
            i.events.iter().any(|e| matches!(e, egui::Event::Paste(_)))
                || (i.modifiers.ctrl && i.key_pressed(egui::Key::V))
        });

        if paste_pressed && !self.is_loading && !self.show_settings {
            if let Some(img_att) = try_get_clipboard_image() {
                self.attachment = Some(img_att);
            }
        }

        // 1. TOP PANEL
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

        // 3. BOTTOM PANEL
        egui::TopBottomPanel::bottom("bottom_panel")
            .resizable(false)
            .show(ctx, |ui| {
                ui.add_space(6.0);

                if let Some(ref att) = self.attachment {
                    let name = att.display_name();
                    let mut remove_att = false;

                    ui.horizontal(|ui| {
                        ui.add_space(4.0);
                        ui.colored_label(egui::Color32::YELLOW, format!("🖼 Lampiran: {}", name));
                        if ui.small_button("❌ Hapus").clicked() {
                            remove_att = true;
                        }
                    });
                    ui.add_space(4.0);

                    if remove_att {
                        self.attachment = None;
                    }
                }

                let input_enabled = !self.api_key.is_empty() && !self.is_loading;
                let bar_height = 42.0;

                ui.horizontal(|ui| {
                    let upload_btn = ui
                        .add_enabled(
                            input_enabled,
                            egui::Button::new("📎").min_size(egui::vec2(bar_height, bar_height)),
                        )
                        .on_hover_text("Pilih Gambar/Video (Atau tekan Ctrl+V untuk paste crop)");

                    if upload_btn.clicked() {
                        if let Some(file) = rfd::FileDialog::new()
                            .add_filter(
                                "Media (Gambar & Video)",
                                &["png", "jpg", "jpeg", "webp", "gif", "mp4", "mov", "avi", "webm"],
                            )
                            .add_filter("Semua File", &["*"])
                            .pick_file()
                        {
                            self.attachment = Some(Attachment::File(file));
                        }
                    }

                    let enter_without_shift =
                        ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);

                    let send_btn_width = 72.0;
                    let spacing = ui.spacing().item_spacing.x * 2.0;
                    let text_box_width = (ui.available_width() - send_btn_width - spacing).max(120.0);

                    ui.allocate_ui_with_layout(
                        egui::vec2(text_box_width, bar_height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(80.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    let text_edit = egui::TextEdit::multiline(&mut self.chat_input)
                                        .desired_rows(2)
                                        .desired_width(text_box_width)
                                        .hint_text(if !self.api_key.is_empty() {
                                            "Ketik pesan... (Enter kirim, Shift+Enter baris baru, Ctrl+V paste gambar)"
                                        } else {
                                            "Harap isi API Key di Settings terlebih dahulu..."
                                        });

                                    let response = ui.add_enabled(input_enabled, text_edit);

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
                        },
                    );

                    let send_btn = ui.add_enabled(
                        input_enabled,
                        egui::Button::new(if self.is_loading { "..." } else { "Kirim" })
                            .min_size(egui::vec2(send_btn_width, bar_height)),
                    );

                    if send_btn.clicked() {
                        self.trigger_send();
                    }
                });

                ui.add_space(6.0);
            });

        // 4. CENTRAL PANEL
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
                        ui.colored_label(
                            egui::Color32::GRAY,
                            "AI sedang berpikir / memproses file...",
                        );
                    }
                });
        });
    }
}

impl ChatApp {
    fn trigger_send(&mut self) {
        let text = self.chat_input.trim().to_string();
        if text.is_empty() && self.attachment.is_none() {
            return;
        }

        let display_msg = if let Some(ref att) = self.attachment {
            let fname = att.display_name();
            if text.is_empty() {
                format!("[🖼 {}]", fname)
            } else {
                format!("[🖼 {}]\n{}", fname, text)
            }
        } else {
            text.clone()
        };

        self.chat_history.push(("Anda".to_string(), display_msg));
        self.is_loading = true;

        let att_to_send = self.attachment.take();
        self.chat_input.clear();

        send_to_gemini(self.api_key.clone(), text, att_to_send, self.tx.clone());
    }
}
