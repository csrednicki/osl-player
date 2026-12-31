use super::{Clock, Device, Engine, Module, Window, export};
use eframe::egui::{
    self, Align2, Color32 as Color, FontId, Key, Painter, Pos2, Rect, RichText, Sense, Shape,
    Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};
use rfd::FileDialog;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

const MODULE_EXTENSIONS: &[&str] = &[
    "adl", "rld", "sc1", "scc", "osl", "osl1", "alb", "lap", "sav", "sns", "med",
];
const SAVE_FORMATS: &[(&str, &str)] = &[
    ("adl", "AdLib module"),
    ("rld", "MT-32 module"),
    ("sc1", "Sound Canvas module"),
    ("ogg", "Ogg Vorbis"),
    ("mp3", "MP3 audio"),
];

pub(super) fn source_height(visible: bool) -> f32 {
    if visible { 135. } else { 0. }
}

const BACKGROUND: Color = Color::from_rgb(19, 23, 30);
const PANEL: Color = Color::from_rgb(26, 34, 43);
const BUTTON: Color = Color::from_rgb(39, 47, 59);
const BORDER: Color = Color::from_rgb(58, 69, 82);
const HOVER: Color = Color::from_rgb(51, 65, 77);
const MINT: Color = Color::from_rgb(95, 231, 190);
const WHITE: Color = Color::from_rgb(237, 242, 248);
const MUTED: Color = Color::from_rgb(164, 178, 193);
const DIM: Color = Color::from_rgb(101, 116, 132);
const WARNING: Color = Color::from_rgb(255, 157, 139);
const LOGO: [f32; 5] = [9.0, 20.0, 29.0, 15.0, 23.0];

pub(super) fn icon() -> egui::IconData {
    let mut rgba = Vec::with_capacity(64 * 64 * 4);
    for y in 0i32..64 {
        for x in 0i32..64 {
            let stripe = LOGO
                .iter()
                .enumerate()
                .any(|(i, h)| (x - (10 + 11 * i as i32)).abs() <= 3 && (y - 32).abs() <= *h as i32);
            rgba.extend(if stripe { MINT } else { BACKGROUND }.to_array());
        }
    }
    egui::IconData {
        rgba,
        width: 64,
        height: 64,
    }
}

pub(super) fn configure(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.global_style_mut(|style| {
        let v = &mut style.visuals;
        v.panel_fill = BACKGROUND;
        v.window_fill = PANEL;
        v.override_text_color = Some(WHITE);
        v.selection.bg_fill = Color::from_rgb(31, 92, 82);
        v.window_stroke = Stroke::new(1.0, BORDER);
        for (widget, fill) in [
            (&mut v.widgets.inactive, BUTTON),
            (&mut v.widgets.hovered, HOVER),
            (&mut v.widgets.active, HOVER),
            (&mut v.widgets.open, HOVER),
        ] {
            widget.weak_bg_fill = fill;
            widget.bg_fill = fill;
            widget.bg_stroke = Stroke::new(1.0, BORDER);
            widget.corner_radius = 6.into();
        }
        style.spacing.button_padding = vec2(12., 6.);
        style.spacing.interact_size.y = 34.;
    });
}

fn area(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

fn text(painter: &Painter, at: Pos2, title: &str, size: f32, color: Color) {
    painter.text(
        at,
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(size),
        color,
    );
}

fn label(ui: &mut Ui, rect: Rect, value: &str, size: f32, color: Color) {
    ui.place(
        rect,
        egui::Label::new(RichText::new(value).size(size).color(color))
            .truncate()
            .halign(egui::Align::Min)
            .selectable(false),
    );
}

fn control(ui: &mut Ui, bounds: Rect, title: &str, enabled: bool) -> bool {
    let id = ui.make_persistent_id(match title {
        "Resume" => "Pause",
        "Cancel" => "Save as…",
        other => other,
    });
    let response = ui.interact(
        bounds,
        id,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, title));
    let hot = enabled && response.hovered();
    let main = enabled && matches!(title, "Play" | "Resume");
    let (fill, ink, edge) = if main {
        (
            if hot {
                Color::from_rgb(131, 247, 211)
            } else {
                MINT
            },
            BACKGROUND,
            MINT,
        )
    } else if enabled {
        (if hot { HOVER } else { BUTTON }, WHITE, BORDER)
    } else {
        (PANEL, DIM, PANEL)
    };
    let p = ui.painter();
    p.rect(
        bounds,
        7,
        fill,
        Stroke::new(1., if response.has_focus() { MINT } else { edge }),
        StrokeKind::Inside,
    );
    let font = FontId::proportional(15.);
    let caption = p.layout_no_wrap(title.into(), font, ink);
    let offset = if matches!(title, "Browse" | "Cancel") {
        0.
    } else {
        11.
    };
    let x = bounds.center().x - caption.size().x * 0.5 + offset;
    let y = bounds.center().y;
    p.galley(pos2(x, y - caption.size().y * 0.5), caption, ink);
    let center = pos2(x - 15., y);
    let line = Stroke::new(1.6, ink);
    match title {
        "Play" | "Resume" => {
            p.add(Shape::convex_polygon(
                vec![
                    center + vec2(-4., -7.),
                    center + vec2(7., 0.),
                    center + vec2(-4., 7.),
                ],
                ink,
                Stroke::NONE,
            ));
        }
        "Pause" => {
            for dx in [-3., 3.] {
                p.rect_filled(
                    Rect::from_center_size(center + vec2(dx, 0.), vec2(3.5, 13.)),
                    1,
                    ink,
                );
            }
        }
        "Stop" => {
            p.rect_filled(Rect::from_center_size(center, vec2(12., 12.)), 2, ink);
        }
        "Open file" => {
            let points = [
                (-8., -6.),
                (-2., -6.),
                (0., -3.),
                (8., -3.),
                (8., 6.),
                (-8., 6.),
                (-8., -6.),
            ];
            p.line(points.map(|(x, y)| center + vec2(x, y)).to_vec(), line);
        }
        "Save as…" => {
            p.line_segment([center + vec2(0., -7.), center + vec2(0., 3.)], line);
            p.line(
                vec![
                    center + vec2(-4., -1.),
                    center + vec2(0., 3.),
                    center + vec2(4., -1.),
                ],
                line,
            );
            p.line_segment([center + vec2(-7., 7.), center + vec2(7., 7.)], line);
        }
        _ => {}
    }
    enabled
        && response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
}

fn combo<T: PartialEq>(
    ui: &mut Ui,
    rect: Rect,
    id: &str,
    value: &mut T,
    choices: Vec<(T, String)>,
    enabled: bool,
) -> bool {
    let mut sub = ui.new_child(UiBuilder::new().id_salt(id).max_rect(rect));
    if !enabled {
        sub.disable();
    }
    sub.spacing_mut().interact_size.y = rect.height();
    let caption = choices
        .iter()
        .find(|(key, _)| key == value)
        .map_or("Select…", |(_, label)| label);
    if choices.len() == 1 {
        ui.painter()
            .rect(rect, 6, PANEL, Stroke::new(1., BORDER), StrokeKind::Inside);
        label(
            ui,
            rect.shrink2(vec2(12., 1.)),
            caption,
            15.,
            if enabled { WHITE } else { MUTED },
        );
        return false;
    }
    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .width(rect.width())
        .truncate()
        .selected_text(RichText::new(caption).size(15.))
        .show_ui(&mut sub, |ui| {
            for (key, name) in choices {
                changed |= ui.selectable_value(value, key, name).changed();
            }
        });
    changed
}

fn clock(time: Duration) -> String {
    let tenths = (time.as_millis() + 50) / 100;
    format!(
        "{:02}:{:02}.{}",
        tenths / 600,
        tenths / 10 % 60,
        tenths % 10
    )
}

/// All dialog titles, filters and suggested paths belong to the window.
/// The desktop presents the prepared dialog with the right native parent.
pub(super) trait Dialogs {
    fn open(&self, dialog: FileDialog) -> Option<PathBuf>;
    fn save(&self, dialog: FileDialog) -> Option<PathBuf>;
}

impl Dialogs for eframe::Frame {
    fn open(&self, dialog: FileDialog) -> Option<PathBuf> {
        dialog.set_parent(self).pick_file()
    }
    fn save(&self, dialog: FileDialog) -> Option<PathBuf> {
        dialog.set_parent(self).save_file()
    }
}

impl Window {
    fn display(&mut self, ui: &mut Ui, panel: Rect) {
        ui.painter().rect(
            panel,
            12,
            PANEL,
            Stroke::new(1., BORDER),
            StrokeKind::Inside,
        );
        let x = panel.left() + 20.;
        let top = panel.top();
        let bottom = panel.bottom();
        let w = panel.width() - 40.;
        let line = area(x, bottom - 21., w, 4.);
        let mut hover = None;
        if !self.duration.is_zero() {
            let strip = Rect::from_min_max(pos2(x, top + 70.), pos2(x + w, bottom - 5.));
            let response = ui
                .interact(
                    strip,
                    ui.make_persistent_id("timeline"),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let position = |pos: Pos2| {
                self.duration
                    .mul_f64(f64::from(((pos.x - x) / w).clamp(0., 1.)))
            };
            if let Some(pos) = response.hover_pos() {
                let time = position(pos);
                hover = Some(pos.x);
                response
                    .clone()
                    .on_hover_text(format!("Seek to {}", clock(time)));
            }
            if let Some(pos) = response.interact_pointer_pos() {
                let time = position(pos);
                if response.clicked() || response.drag_stopped() {
                    self.seek(time);
                } else if response.dragged() {
                    self.seeking = Some(time);
                }
            } else if response.drag_stopped() {
                self.seeking = None;
            }
        }
        let elapsed = self.seeking.unwrap_or(self.elapsed);
        let progress;
        let (state, color) = if self.seeking.is_some() {
            ("SEEKING", MINT)
        } else if let Some(percent) = self
            .running
            .as_ref()
            .and_then(|job| job.control.preparation())
            && !self.elapsed.is_zero()
        {
            progress = format!("SEEKING  {percent}%");
            (progress.as_str(), MINT)
        } else if self.paused() {
            ("PAUSED", Color::from_rgb(255, 199, 110))
        } else if self.running.is_some() {
            ("PLAYING", MINT)
        } else if self.can_play() {
            ("READY", MINT)
        } else if self.module.is_some() {
            ("LOADED", MUTED)
        } else {
            ("IDLE", MUTED)
        };
        let p = ui.painter();
        p.circle_filled(pos2(x + 4., top + 23.), 3.5, color);
        p.text(
            pos2(x + 16., top + 23.),
            Align2::LEFT_CENTER,
            state,
            FontId::monospace(13.),
            color,
        );
        let total = if self.measuring.is_some() && self.duration.is_zero() {
            "--:--.-".to_owned()
        } else {
            clock(self.duration)
        };
        let times = format!("{}  /  {total}", clock(elapsed));
        p.text(
            pos2(x + w, top + 23.),
            Align2::RIGHT_CENTER,
            times,
            FontId::monospace(14.),
            WHITE,
        );

        if let Some(module) = &self.module {
            let song = &module.songs()[self.options.song];
            let unit = |n, word| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
            let line = format!(
                "{}   ·   {} ch   ·   {}   ·   {}   ·   File {} Hz   ·   {}/row",
                Module::legacy_format(&self.raw).unwrap_or("OSL1"),
                song.channels(),
                unit(module.instruments(), "instrument"),
                unit(song.orders(), "order"),
                song.initial_rate(),
                unit(usize::from(song.ticks_per_row()), "tick")
            );
            label(ui, area(x, top + 41., w, 21.), &line, 14., MUTED);
            let p = ui.painter();
            let step = w / self.activity.len() as f32;
            let height = (panel.height() - 105.).max(8.);
            let center = bottom - 33. - height * 0.5;
            for (i, &v) in self.activity.iter().enumerate() {
                let h = (v * height).max(3.);
                let bar = Rect::from_center_size(
                    pos2(x + (i as f32 + 0.5) * step, center),
                    vec2((step * 0.65).clamp(1.0, 7.0), h),
                );
                p.rect_filled(
                    bar,
                    2,
                    if v > 0. {
                        Color::from_rgb(65, 169, 148)
                    } else {
                        BORDER
                    },
                );
            }
        } else {
            let center = panel.center();
            p.text(
                center - vec2(0., 23.),
                Align2::CENTER_CENTER,
                "Drop a module here",
                FontId::proportional(24.),
                WHITE,
            );
            p.text(
                center + vec2(0., 8.),
                Align2::CENTER_CENTER,
                "AdLib  ·  MT-32  ·  Sound Canvas  ·  SNES",
                FontId::proportional(15.),
                MUTED,
            );
            p.text(
                center + vec2(0., 34.),
                Align2::CENTER_CENTER,
                format!("Song modules    .{}", MODULE_EXTENSIONS.join("    .")),
                FontId::proportional(13.),
                MUTED,
            );
        }

        let progress = if self.duration.is_zero() {
            0.0
        } else {
            (elapsed.as_secs_f32() / self.duration.as_secs_f32()).clamp(0.0, 1.0)
        };
        let p = ui.painter();
        p.rect_filled(line, 2, BORDER);
        if self.module.is_some() {
            let mut active = line;
            active.max.x = x + w * progress;
            p.rect_filled(active, 2, MINT);
            p.circle_filled(active.right_center(), 5., MINT);
            if let Some(hover) = hover {
                p.line_segment(
                    [pos2(hover, top + 71.), pos2(hover, bottom - 12.)],
                    Stroke::new(1.5, WHITE),
                );
            }
        }
    }

    fn header(&mut self, ui: &mut Ui, bounds: Rect) {
        let x = bounds.left();
        let top = bounds.top();
        let center = top + 32.;
        let p = ui.painter();
        for (i, h) in LOGO.iter().enumerate() {
            let at = pos2(x + 2. + i as f32 * 5.5, center);
            p.rect_filled(Rect::from_center_size(at, vec2(3.5, *h)), 2, MINT);
        }
        text(p, pos2(x + 38., center), "OSL Player", 21., WHITE);
        let width = (bounds.width() * 0.56).round();
        let title = area(bounds.right() - width, center - 17., width, 34.);
        text(p, pos2(title.left() - 48., center), "Song", 14., MUTED);
        let Some(module) = &self.module else {
            p.rect_filled(title, 6, PANEL);
            text(p, title.left_center() + vec2(13., 0.), "—", 16., DIM);
            return;
        };
        let songs = module
            .songs()
            .iter()
            .enumerate()
            .map(|(i, song)| {
                let name = match (module.title(), song.title()) {
                    ("", "") => format!("Song {}", i + 1),
                    (title, "") => title.to_owned(),
                    ("", name) => name.to_owned(),
                    (title, name) if title != name && !title.eq_ignore_ascii_case("untitled") => {
                        format!("{title}  ·  {name}")
                    }
                    (_, name) => name.to_owned(),
                };
                (i, format!("{:02}   {name}", i + 1))
            })
            .collect();
        if combo(
            ui,
            title,
            "song",
            &mut self.options.song,
            songs,
            self.running.is_none(),
        ) {
            self.options.order = 0;
            self.select_song();
        }
    }

    fn file_path(&self, ui: &mut Ui, rect: Rect) {
        if self.module.is_none() {
            return;
        }
        // Keep the filename visible even when the path spans many folders.
        let path = self.options.file.to_string_lossy();
        let response = ui
            .interact(rect, ui.make_persistent_id("path"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!("{path}\nClick to copy the path"));
        if response.clicked() {
            ui.ctx().copy_text(path.to_string());
        }
        let color = if response.hovered() { WHITE } else { MUTED };
        let p = ui.painter();
        let font = FontId::proportional(13.);
        let mut line = p.layout_no_wrap(path.to_string(), font.clone(), color);
        if line.size().x > rect.width() {
            let offsets: Vec<_> = path.char_indices().map(|(i, _)| i).collect();
            let fit = |i: usize| p.layout_no_wrap(format!("…{}", &path[i..]), font.clone(), color);
            let start = offsets.partition_point(|&i| fit(i).size().x > rect.width());
            line = fit(offsets.get(start).copied().unwrap_or(path.len()));
        }
        p.galley(
            rect.left_center() - vec2(0., line.size().y * 0.5),
            line,
            color,
        );
    }

    fn playback(&mut self, ui: &mut Ui, row: Rect, engine: Rect) {
        let idle = self.running.is_none();
        let p = ui.painter();
        text(
            p,
            pos2(engine.left(), engine.top() - 15.),
            "Playback device",
            14.,
            MUTED,
        );
        let Some(module) = &self.module else {
            p.rect_filled(engine, 6, PANEL);
            text(p, engine.left_center() + vec2(13., 0.), "—", 16., DIM);
            return;
        };
        let engines = match module.device() {
            Device::AdLib => vec![(Engine::AdLib, "AdLib  ·  OPL2".into())],
            Device::Snes => vec![(Engine::Snes, "SNES  ·  BRR".into())],
            Device::Mt32 => vec![
                (Engine::Mt32, "MT-32  ·  ROM".into()),
                (Engine::Midi, "MIDI output".into()),
            ],
            Device::SoundCanvas => vec![
                (Engine::SoundFont, "Sound Canvas  ·  SF2".into()),
                (Engine::Midi, "MIDI output".into()),
            ],
            Device::Other(_) => vec![],
        };
        if combo(
            ui,
            engine,
            "engine",
            &mut self.options.engine,
            engines,
            idle,
        ) {
            self.update_engine();
            // The MIDI port needs an extra row on the next layout pass.
            ui.ctx().request_repaint();
            return;
        }
        if self.options.engine == Engine::Midi {
            let x = row.left();
            let width = row.width();
            let row = row.top() + 62.;
            text(ui.painter(), pos2(x, row), "MIDI port", 14., MUTED);
            let placeholder = if self.ports.is_empty() {
                "No MIDI outputs detected"
            } else {
                "Select a MIDI output"
            };
            let mut ports = vec![(None, placeholder.into())];
            ports.extend(
                self.ports
                    .iter()
                    .enumerate()
                    .map(|(i, name)| (Some(i), name.clone())),
            );
            combo(
                ui,
                area(x + 115., row - 17., width - 115., 34.),
                "port",
                &mut self.options.port,
                ports,
                idle,
            );
        }
    }

    fn speed(&mut self, ui: &mut Ui, bounds: Rect) {
        let x = bounds.left();
        let y = bounds.top();
        text(ui.painter(), pos2(x, y - 15.), "Speed", 14., MUTED);
        let gap = 6.;
        let step = ((bounds.width() - 96.) / 3.).round();
        for (i, (name, value)) in [
            ("Auto", Clock::Timer),
            ("50 Hz", Clock::Fixed(50000)),
            ("60 Hz", Clock::Fixed(60000)),
        ]
        .into_iter()
        .enumerate()
        {
            let selected = self.options.clock == value;
            let caption = RichText::new(name)
                .color(if selected { MINT } else { WHITE })
                .size(14.);
            let mut response = ui.place(
                area(x + i as f32 * step, y, step - gap, 34.),
                egui::Button::new(caption).selected(selected),
            );
            if value == Clock::Timer {
                response =
                    response.on_hover_text("Follow the module timer, including tempo changes.");
            }
            if response.clicked() {
                self.set_clock(value);
            }
        }
        let native = self
            .module
            .as_ref()
            .map_or(50, |m| m.songs()[self.options.song].initial_rate());
        let mut value = self.options.clock.display_hz(native);
        let input = egui::DragValue::new(&mut value)
            .range(0.001..=f64::from(super::RATE))
            .speed(0.1)
            .max_decimals(3)
            .update_while_editing(false)
            .custom_parser(|s| {
                s.trim()
                    .trim_end_matches("Hz")
                    .trim()
                    .replace(',', ".")
                    .parse()
                    .ok()
            })
            .suffix(" Hz");
        let response = ui
            .place(
                area(x + 3. * step, y, bounds.width() - 3. * step, 34.),
                input,
            )
            .on_hover_text(
                "Click to type a frequency or drag to adjust. Audio exports use this speed.",
            );
        if response.changed()
            && let Ok(clock) = Clock::fixed(value)
        {
            self.set_clock(clock);
        }
    }

    fn settings_divider(&mut self, ui: &mut Ui, outer: Rect, rect: Rect) {
        let show = self.options.show_instruments;
        let response = ui
            .interact(rect, ui.make_persistent_id("settings"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Settings"));
        let x = rect.left();
        let y = rect.center().y;
        let p = ui.painter();
        let ink = if response.hovered() || response.has_focus() {
            MINT
        } else {
            WHITE
        };
        let arrow = if show {
            [
                pos2(x + 2., y - 2.),
                pos2(x + 7., y + 3.),
                pos2(x + 12., y - 2.),
            ]
        } else {
            [pos2(x + 4., y - 5.), pos2(x + 9., y), pos2(x + 4., y + 5.)]
        };
        p.line(arrow.into(), Stroke::new(1.7, ink));
        text(p, pos2(x + 23., y), "Settings", 15., ink);
        p.line_segment(
            [pos2(x + 94., y), pos2(rect.right(), y)],
            Stroke::new(1., BORDER),
        );
        if response.clicked() {
            self.options.show_instruments = !show;
            self.paths_changed = true;
            self.save_paths();
            let extra = source_height(!show);
            let min = vec2(618., 507. + extra);
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::MinInnerSize(min));
            if !ui.input(|i| i.viewport().maximized.unwrap_or(false)) {
                let height = (outer.height() + extra - source_height(show)).max(min.y);
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(
                        outer.width(),
                        height,
                    )));
            }
            ui.ctx().request_repaint();
        }
    }

    fn sources(&mut self, ui: &mut Ui, dialogs: &impl Dialogs, bounds: Rect) {
        let idle = self.running.is_none();
        let mut commit = false;
        let rom_folder = self
            .options
            .control_rom
            .as_deref()
            .or(self.options.pcm_rom.as_deref())
            .and_then(Path::parent)
            .map(Path::to_owned);
        let fields = [
            (
                "SoundFont SF2",
                "Choose a SoundFont file",
                "sf2",
                &mut self.options.soundfont,
            ),
            (
                "MT-32 Control",
                "Choose the control ROM",
                "rom",
                &mut self.options.control_rom,
            ),
            (
                "MT-32 PCM",
                "Choose the PCM ROM",
                "rom",
                &mut self.options.pcm_rom,
            ),
        ];
        for (i, (caption, hint, ext, field)) in fields.into_iter().enumerate() {
            let y = bounds.top() + i as f32 * 45.;
            let mut row = ui.new_child(UiBuilder::new().id_salt(caption).max_rect(area(
                bounds.left(),
                y,
                bounds.width(),
                34.,
            )));
            if !idle {
                row.disable();
            }
            text(
                row.painter(),
                pos2(bounds.left(), y + 17.),
                caption,
                14.,
                MUTED,
            );
            let editor = area(bounds.left() + 115., y, bounds.width() - 215., 34.);
            let mut value = field
                .as_deref()
                .unwrap_or(Path::new(""))
                .to_string_lossy()
                .into_owned();
            let input = egui::TextEdit::singleline(&mut value)
                .id_salt(caption)
                .font(FontId::proportional(14.))
                .text_color(WHITE)
                .hint_text(RichText::new(hint).color(MUTED))
                .desired_width(editor.width())
                .align(Align2::LEFT_CENTER)
                .frame(
                    egui::Frame::NONE
                        .fill(PANEL)
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(10, 7))
                        .stroke(Stroke::new(1., BORDER)),
                );
            let response = row.place(editor, input);
            if response.changed() {
                *field = (!value.is_empty()).then(|| value.into());
                self.paths_changed = true;
            }
            commit |= response.lost_focus();
            if let Some(path) = field.as_deref() {
                response.on_hover_text(path.display().to_string());
            }
            if control(
                &mut row,
                area(bounds.right() - 90., y, 90., 34.),
                "Browse",
                idle,
            ) {
                let mut picker = FileDialog::new()
                    .set_title(hint)
                    .add_filter(caption, &[ext])
                    .add_filter("All files", &["*"]);
                if let Some(parent) = field.as_deref().and_then(Path::parent) {
                    picker = picker.set_directory(parent);
                } else if ext == "rom"
                    && let Some(folder) = &rom_folder
                {
                    picker = picker.set_directory(folder);
                }
                if let Some(selected) = dialogs.open(picker) {
                    *field = Some(selected);
                    self.paths_changed = true;
                    commit = true;
                }
            }
        }
        if commit {
            self.save_paths();
        }
    }

    fn save(&mut self, dialogs: &impl Dialogs) {
        let stem = self
            .options
            .file
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        let name = if export::module_device(self.format).is_some() {
            format!("{stem}-converted.{}", self.format)
        } else {
            format!("{stem}-{:02}.{}", self.options.song + 1, self.format)
        };
        let Some(&(_, filter)) = SAVE_FORMATS.iter().find(|(ext, _)| *ext == self.format) else {
            return;
        };
        let request = FileDialog::new()
            .set_title("Save as")
            .add_filter(filter, &[self.format])
            .set_file_name(name);
        if let Some(mut output) = dialogs.save(request) {
            if output.extension().is_none() {
                output.set_extension(self.format);
                if output.exists() {
                    self.notice(
                        "A file with this extension already exists. Choose a different name.",
                        true,
                    );
                    return;
                }
            }
            self.save_to(output);
        }
    }

    fn controls(&mut self, ui: &mut Ui, dialogs: &impl Dialogs, row: Rect) {
        let x = row.left();
        let y = row.top();
        let idle = self.running.is_none();
        let ready = idle && self.can_play();
        let playing = !idle;
        if control(ui, area(x, y, 97., 40.), "Play", ready) {
            self.play_from(false);
        }
        let pause = if self.paused() { "Resume" } else { "Pause" };
        if control(ui, area(x + 105., y, 105., 40.), pause, playing) {
            self.play_or_pause();
        }
        if control(
            ui,
            area(x + 218., y, 92., 40.),
            "Stop",
            playing || !self.elapsed.is_zero(),
        ) {
            self.stop();
        }
        if combo(
            ui,
            area(row.right() - 222., y, 92., 40.),
            "format",
            &mut self.format,
            SAVE_FORMATS
                .iter()
                .map(|&(ext, _)| (ext, ext.to_ascii_uppercase()))
                .collect(),
            self.saving.is_none(),
        ) {
            self.notice("", false);
        }
        let export = area(row.right() - 121., y, 121., 40.);
        if let Some(job) = &self.saving {
            if control(ui, export, "Cancel", true) {
                job.control.stop();
            }
        } else if control(ui, export, "Save as…", self.can_save())
            || (self.can_save() && ui.input(|i| i.modifiers.command && i.key_pressed(Key::S)))
        {
            self.save(dialogs);
        }
    }

    pub(super) fn status(&self) -> (String, Color) {
        if !self.message.is_empty() {
            return (
                self.message.clone(),
                if self.error { WARNING } else { MINT },
            );
        }
        if let Some(job) = &self.saving {
            let text = if export::module_device(self.format).is_some() {
                "Converting all songs…".to_owned()
            } else {
                format!(
                    "Exporting {}   {}  /  {}",
                    self.format.to_ascii_uppercase(),
                    clock(job.control.elapsed()),
                    clock(self.save_length)
                )
            };
            return (text, MINT);
        }
        if self.module.is_some() && export::module_device(self.format).is_some() {
            return (
                format!(
                    "Save all songs as {} with original timing. Missing instruments will be approximated.",
                    self.format.to_ascii_uppercase()
                ),
                MUTED,
            );
        }
        if let Some(module) = &self.module {
            let options = &self.options;
            if let Err(error) = options.validate(module) {
                return (error.to_string(), WARNING);
            }
            let hint = match options.engine {
                Engine::Mt32 if options.control_rom.is_none() && options.pcm_rom.is_none() => {
                    Some("Choose both MT-32 ROM files to play or export this song.")
                }
                Engine::Mt32 if options.control_rom.is_none() => {
                    Some("Choose the MT-32 control ROM.")
                }
                Engine::Mt32 if options.pcm_rom.is_none() => Some("Choose the MT-32 PCM ROM."),
                Engine::SoundFont if options.soundfont.is_none() => {
                    Some("Choose a SoundFont SF2 file to play or export this song.")
                }
                Engine::Midi if module.device() == Device::Mt32 => Some(
                    "MIDI sends setup to a system port. To use ROMs, select MT-32 · ROM in Playback device.",
                ),
                Engine::Midi => Some(
                    "MIDI sends setup to a system port. For SF2, select Sound Canvas · SF2 in Playback device.",
                ),
                _ => None,
            };
            if let Some(hint) = hint {
                return (hint.into(), MUTED);
            }
            if self.activity.iter().all(|&value| value == 0.) {
                return ("This song contains no notes.".into(), MUTED);
            }
        }
        (String::new(), MUTED)
    }

    pub(super) fn draw(&mut self, ui: &mut Ui, dialogs: &impl Dialogs) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(BACKGROUND))
            .show(ui, |ui| {
                let outer = ui.max_rect();
                let x = outer.left() + 24.;
                let right = outer.right() - 24.;
                let width = right - x;
                let y = outer.top();
                let bottom = outer.bottom();
                let extra = source_height(self.options.show_instruments);
                let midi_row = if self.module.is_some() && self.options.engine == Engine::Midi {
                    45.
                } else {
                    0.
                };
                let row = area(x, bottom - 211. - extra - midi_row, width, 34.);
                let compact = width < 625.;
                let gap = if compact { 10. } else { 16. };
                let open_width = if compact { 108. } else { 124. };
                let speed_width = if compact { 264. } else { 300. };
                let speed = area(x + open_width + gap, row.top(), speed_width, row.height());
                let engine = area(
                    speed.right() + gap,
                    row.top(),
                    right - speed.right() - gap,
                    row.height(),
                );
                let dropped =
                    ui.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()));
                let open = control(
                    ui,
                    area(x, row.top(), open_width, row.height()),
                    "Open file",
                    true,
                );
                if open || ui.input(|i| i.modifiers.command && i.key_pressed(Key::O)) {
                    let request = FileDialog::new()
                        .set_title("Open song module")
                        .add_filter("Song modules", MODULE_EXTENSIONS)
                        .add_filter("All files", &["*"]);
                    if let Some(path) = dialogs.open(request) {
                        self.open(path, false);
                    }
                } else if let Some(path) = dropped {
                    self.open(path, false);
                }
                if !ui.ctx().egui_wants_keyboard_input() {
                    if ui.input(|i| i.key_pressed(Key::Escape)) {
                        self.stop();
                    }
                    if ui.input(|i| i.key_pressed(Key::Space)) {
                        self.play_or_pause();
                    }
                    let step = Duration::from_secs(5);
                    if ui.input(|i| i.key_pressed(Key::ArrowLeft)) {
                        self.seek(self.elapsed.saturating_sub(step));
                    } else if ui.input(|i| i.key_pressed(Key::ArrowRight)) {
                        self.seek(self.elapsed.saturating_add(step));
                    } else if ui.input(|i| i.key_pressed(Key::Home)) {
                        self.seek(Duration::ZERO);
                    }
                }

                self.header(ui, area(x, y, width, 64.));
                self.display(ui, area(x, y + 69., width, row.top() - y - 103.));
                self.speed(ui, speed);
                self.playback(ui, row, engine);
                self.file_path(ui, area(x, bottom - 166. - extra, width, 23.));
                let visible = self.options.show_instruments;
                self.settings_divider(ui, outer, area(x, bottom - 140. - extra, width, 30.));
                if visible {
                    self.sources(ui, dialogs, area(x, bottom - 236., width, 124.));
                }
                self.controls(ui, dialogs, area(x, bottom - 79., width, 40.));
                let (message, color) = self.status();
                label(ui, area(x, bottom - 32., width, 22.), &message, 13., color);
            });
    }
}
