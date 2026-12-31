//! Window state and background work. Device access and encoding stay off the UI thread.
#[cfg(test)]
mod tests;
mod view;
use super::{
    Action, Clock, Engine, Options, Result, Session, Transport, audio, config, export, parse_file,
    process, read_file, render::RATE,
};
use crate::{Device, Module};
use eframe::egui;
use std::{
    path::PathBuf,
    sync::Arc,
    thread::{self, JoinHandle},
    time::Duration,
};

fn prepare(mut options: Options, path: PathBuf) -> (Window, eframe::NativeOptions) {
    let error = config::load(&mut options, &path)
        .err()
        .map(|e| e.to_string());
    let extra = view::source_height(options.show_instruments);
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([716., 532. + extra])
            .with_min_inner_size([618., 507. + extra])
            .with_icon(view::icon())
            .with_drag_and_drop(true),
        centered: true,
        ..Default::default()
    };
    // Measure a file passed on the command line while the native window
    // and graphics context are being initialized.
    let mut window = Window::new(options);
    window.config_path = Some(path);
    if let Some(message) = error {
        window.notice(message, true);
    }
    (window, native)
}

pub(super) fn run(options: Options) -> Result<()> {
    let (window, native) = prepare(options, config::location()?);
    eframe::run_native(
        "OSL Player",
        native,
        Box::new(move |cc| {
            view::configure(&cc.egui_ctx);
            Ok(Box::new(window))
        }),
    )?;
    Ok(())
}

type Outcome<T> = std::result::Result<T, String>;

struct Job<T> {
    control: Transport,
    handle: JoinHandle<Outcome<T>>,
}

impl<T: Send + 'static> Job<T> {
    fn start(work: impl FnOnce(&Transport) -> Result<T> + Send + 'static) -> Self {
        Self::with_control(Transport::default(), work)
    }

    fn with_control(
        control: Transport,
        work: impl FnOnce(&Transport) -> Result<T> + Send + 'static,
    ) -> Self {
        let other = control.clone();
        let handle = thread::spawn(move || work(&other).map_err(|e| e.to_string()));
        Self { control, handle }
    }

    fn poll(job: &mut Option<Self>) -> Option<Outcome<T>> {
        if !job.as_ref()?.handle.is_finished() {
            return None;
        }
        let job = job.take()?;
        let result = job
            .handle
            .join()
            .unwrap_or_else(|_| Err("Audio worker failed".into()));
        Some(result)
    }

    fn cancel(self) {
        self.control.stop();
        let _ = self.handle.join();
    }
}

struct Measurement {
    duration: Duration,
    cursor: Option<(Duration, Duration)>,
}

struct Window {
    options: Options,
    config_path: Option<PathBuf>,
    paths_changed: bool,
    module: Option<Arc<Module>>,
    raw: Arc<[u8]>,
    activity: Vec<f32>,
    measuring: Option<Job<Measurement>>,
    measured_clock: Clock,
    duration: Duration,
    running: Option<Job<()>>,
    elapsed: Duration,
    seeking: Option<Duration>,
    saving: Option<Job<String>>,
    save_length: Duration,
    ports: Vec<String>,
    format: &'static str,
    message: String,
    error: bool,
}

impl Drop for Window {
    fn drop(&mut self) {
        self.save_paths();
        if let Some(job) = self.saving.take() {
            job.cancel();
        }
        if let Some(job) = self.measuring.take() {
            job.cancel();
        }
        if let Some(job) = self.running.take() {
            job.cancel();
        }
    }
}

impl Window {
    fn new(mut options: Options) -> Self {
        let initial = std::mem::take(&mut options.file);
        let mut window = Self {
            options,
            config_path: None,
            paths_changed: false,
            module: None,
            raw: Arc::default(),
            saving: None,
            save_length: Duration::ZERO,
            seeking: None,
            activity: Vec::new(),
            measuring: None,
            measured_clock: Clock::Timer,
            running: None,
            duration: Duration::ZERO,
            elapsed: Duration::ZERO,
            ports: Vec::new(),
            format: "ogg",
            message: String::new(),
            error: false,
        };
        if !initial.as_os_str().is_empty() {
            window.open(initial, true);
        }
        window
    }

    fn notice(&mut self, message: impl Into<String>, error: bool) {
        self.message = message.into();
        self.error = error;
    }

    fn save_paths(&mut self) {
        let Some(file) = &self.config_path else {
            return;
        };
        if !self.paths_changed {
            return;
        }
        let directory = file.parent().unwrap_or(std::path::Path::new("."));
        for field in [
            &mut self.options.soundfont,
            &mut self.options.control_rom,
            &mut self.options.pcm_rom,
        ] {
            if let Some(path) = field {
                let text = path.to_string_lossy();
                let text = text.trim().trim_matches('"');
                *field = (!text.is_empty()).then(|| directory.join(text));
            }
        }
        match config::save(&self.options, file) {
            Ok(()) => {
                self.paths_changed = false;
                self.notice("", false);
            }
            Err(error) => self.notice(format!("Cannot save config.txt. {error}"), true),
        }
    }

    fn open(&mut self, path: PathBuf, initial: bool) {
        let loaded = read_file(&path).and_then(|raw| {
            let module = parse_file(&path, &raw)?;
            Ok((Arc::new(module), Arc::from(raw)))
        });
        let (module, raw) = match loaded {
            Ok(pair) => pair,
            Err(error) => {
                self.notice(error.to_string(), true);
                return;
            }
        };
        let autoplay = self
            .running
            .as_ref()
            .is_some_and(|job| !job.control.stopped());
        if !initial {
            self.options.song = 0;
            self.options.order = 0;
            self.options.start_frame = 0;
            // Do not send setup messages for a different synth to a live port.
            if self
                .module
                .as_ref()
                .is_none_or(|old| old.device() != module.device())
            {
                self.options.engine = Engine::Auto;
                self.options.port = None;
            }
        }
        if self.options.song >= module.songs().len()
            || usize::from(self.options.order) >= module.songs()[self.options.song].orders()
        {
            self.notice("Song or order outside this module", true);
            return;
        }
        let requested = self.options.engine;
        self.options.engine = match module.device() {
            Device::AdLib => Engine::AdLib,
            Device::Snes => Engine::Snes,
            Device::Other(_) => Engine::Auto,
            _ if requested == Engine::Midi || self.options.port.is_some() => Engine::Midi,
            Device::Mt32 => Engine::Mt32,
            Device::SoundCanvas => Engine::SoundFont,
        };
        if autoplay {
            self.stop();
        }
        self.options.file = std::path::absolute(&path).unwrap_or(path);
        self.raw = raw;
        self.module = Some(module);
        self.select_song();
        self.elapsed = Duration::from_secs_f64(self.options.start_frame as f64 / f64::from(RATE));
        self.update_engine();
        if autoplay && self.can_play() {
            self.play_from(false);
        }
        if requested != Engine::Auto && requested != self.options.engine {
            self.notice(
                "Selected a compatible playback method for this module.",
                false,
            );
        }
    }

    fn update_engine(&mut self) {
        self.notice("", false);
        if self.options.engine == Engine::Midi {
            self.set_ports(audio::port_names());
        } else {
            self.options.port = None;
        }
    }

    fn set_ports(&mut self, found: Result<Vec<String>>) {
        match found {
            Ok(ports) => self.ports = ports,
            Err(error) => {
                self.ports.clear();
                self.notice(error.to_string(), true);
            }
        }
        if self.options.port.is_none() {
            self.options.port = self.ports.iter().position(|name| audio::system_synth(name));
        }
    }

    fn select_song(&mut self) {
        self.duration = Duration::ZERO;
        self.elapsed = Duration::ZERO;
        self.seeking = None;
        self.notice("", false);
        if let Some(module) = &self.module {
            self.activity = note_density(&module.songs()[self.options.song]);
        }
        self.measure();
    }

    fn measure(&mut self) {
        if let Some(job) = self.measuring.take() {
            job.cancel();
        }
        let Some(module) = self.module.clone() else {
            return;
        };
        let options = self.options.clone();
        let previous = self.measured_clock;
        let elapsed = self.elapsed;
        let remap = self.running.is_none() && !elapsed.is_zero() && elapsed < self.duration;
        self.measuring = Some(Job::start(move |control| {
            let mut session = Session::new((), module, &options)?;
            let mut cursor = None;
            while !control.stopped() && session.advance() {
                if remap && cursor.is_none() {
                    cursor = session
                        .map_cursor(previous, elapsed)
                        .map(|pos| (elapsed, pos));
                }
            }
            Ok(Measurement {
                duration: session.elapsed(),
                cursor,
            })
        }));
    }

    fn can_play(&self) -> bool {
        self.module
            .as_ref()
            .is_some_and(|m| self.options.resolve(m).is_ok())
            && (self.options.engine != Engine::Midi
                || self.options.port.is_some_and(|i| i < self.ports.len()))
    }

    fn paused(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|job| job.control.paused())
    }

    fn set_clock(&mut self, clock: Clock) {
        if clock == self.options.clock {
            return;
        }
        self.options.clock = clock;
        if let Some(job) = &self.running {
            job.control.set_clock(clock);
        }
        self.measure();
    }

    fn play_from(&mut self, paused: bool) {
        self.save_paths();
        if !self.can_play() {
            return;
        }
        let Some(module) = self.module.clone() else {
            return;
        };
        let mut options = self.options.clone();
        options.action = Action::Play;
        if !self.duration.is_zero() && self.elapsed >= self.duration {
            self.elapsed = Duration::ZERO;
        }
        options.start_frame = (self.elapsed.as_secs_f64() * f64::from(RATE)).round() as u64;
        let previous = self.running.take();
        if let Some(job) = &previous {
            job.control.stop();
        }
        let control = Transport::default();
        control.update(options.start_frame);
        control.pause(paused);
        self.notice("", false);
        self.running = Some(Job::with_control(control, move |control| {
            // Release the previous audio device before opening the new one.
            // Joining here keeps file changes and repeated seeks responsive.
            if let Some(previous) = previous {
                let _ = previous.handle.join();
            }
            if control.stopped() {
                return Ok(());
            }
            process(module, &options, control)
        }));
    }

    fn seek(&mut self, position: Duration) {
        self.seeking = None;
        if self.duration.is_zero() {
            return;
        }
        self.elapsed = position.min(self.duration);
        if self.elapsed == self.duration {
            if let Some(job) = &self.running {
                job.control.stop();
            }
        } else if self.running.is_some() {
            self.play_from(self.paused());
        }
    }

    fn play_or_pause(&mut self) {
        if let Some(job) = &self.running {
            job.control.pause(!job.control.paused());
        } else {
            self.play_from(false);
        }
    }

    fn stop(&mut self) {
        if let Some(job) = &self.running {
            job.control.stop();
        }
        self.seeking = None;
        self.elapsed = Duration::ZERO;
    }

    fn can_save(&self) -> bool {
        self.saving.is_none()
            && self.module.is_some()
            && (export::module_device(self.format).is_some()
                || (self.can_play() && self.options.engine != Engine::Midi))
    }

    fn save_to(&mut self, path: PathBuf) {
        self.save_paths();
        if !self.can_save() {
            return;
        }
        let Some(module) = self.module.clone() else {
            return;
        };
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(self.format))
        {
            self.notice(
                format!("Choose a filename ending in .{}", self.format),
                true,
            );
            return;
        }
        let raw = self.raw.clone();
        let mut options = self.options.clone();
        options.start_frame = 0;
        options.overwrite = path.exists();
        options.output = Some(path.clone());
        self.save_length = self.duration;
        self.notice("", false);
        self.saving = Some(Job::start(move |control| {
            if export::target(&path).is_some() {
                return export::save_module(&raw, &options, control);
            }
            options.action = Action::Export;
            process(module, &options, control)?;
            Ok(format!("Saved {}", path.display()))
        }));
    }

    fn poll(&mut self) {
        match Job::poll(&mut self.measuring) {
            Some(Ok(Measurement { duration, cursor })) => {
                if self.running.is_none() && !self.duration.is_zero() {
                    if let Some((before, after)) = cursor
                        && self.elapsed == before
                    {
                        self.elapsed = after;
                    } else if self.elapsed == self.duration {
                        self.elapsed = duration;
                    } else if self.measured_clock == Clock::Outdoor {
                        // The retrace divider can skip or double a tracker tick.
                        self.elapsed = duration
                            .mul_f64(self.elapsed.as_secs_f64() / self.duration.as_secs_f64());
                    }
                }
                self.measured_clock = self.options.clock;
                self.duration = duration;
                self.elapsed = self.elapsed.min(duration);
            }
            Some(Err(message)) => self.notice(message, true),
            None => {}
        }
        if let Some(job) = self.running.as_ref() {
            let stopped = job.control.stopped();
            if !stopped {
                self.elapsed = job.control.elapsed();
            }
            if let Some(result) = Job::poll(&mut self.running)
                && !stopped
            {
                if let Err(message) = result {
                    self.elapsed = Duration::ZERO;
                    self.notice(message, true);
                } else if !self.duration.is_zero() {
                    self.elapsed = self.duration;
                }
            }
        }
        match Job::poll(&mut self.saving) {
            Some(Ok(message)) => self.notice(message, false),
            Some(Err(message)) if message.ends_with("cancelled") => {
                self.notice("Save cancelled", false)
            }
            Some(Err(message)) => self.notice(message, true),
            None => {}
        }
    }
}

// This is an overview of the stored notes, independent of playback speed.
// The time bar below it follows the actual sequencer, including jumps.
fn note_density(song: &crate::Song) -> Vec<f32> {
    let rows = song.rows();
    let mut bins = vec![0.0f32; rows.min(160)];
    let mut index = 0;
    for &id in &song.order {
        let pattern = &song.patterns[usize::from(id)];
        for row in 0..pattern.rows {
            let notes = pattern
                .row(row)
                .iter()
                .flat_map(|cell| cell.notes)
                .filter(|n| *n != 0)
                .count();
            let bin = index * bins.len() / rows;
            bins[bin] += notes as f32;
            index += 1;
        }
    }
    let peak = bins.iter().copied().fold(1.0, f32::max);
    for value in &mut bins {
        *value = (*value / peak).sqrt();
    }
    bins
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.poll();
        self.draw(ui, frame);
        if self.running.is_some() || self.measuring.is_some() || self.saving.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(32));
        }
    }
}
