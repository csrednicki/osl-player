use super::*;
use crate::app::common::{fixture, sequence};
use egui::{Context, Event, PointerButton, RawInput, Rect, pos2, vec2};
use std::{fs, path::Path};

#[derive(Debug)]
struct DropFile(PathBuf);

impl egui::DroppedFile for DropFile {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Outcome<Vec<u8>> {
        fs::read(&self.0).map_err(|e| e.to_string())
    }
}

#[derive(Default)]
struct TestDialogs {
    open: Option<PathBuf>,
    save: Option<PathBuf>,
}

impl view::Dialogs for TestDialogs {
    fn open(&self, _: rfd::FileDialog) -> Option<PathBuf> {
        self.open.clone()
    }
    fn save(&self, _: rfd::FileDialog) -> Option<PathBuf> {
        self.save.clone()
    }
}

fn draw(window: &mut Window, ctx: &Context, input: RawInput) {
    draw_with(window, ctx, input, &TestDialogs::default());
}

fn draw_with(
    window: &mut Window,
    ctx: &Context,
    input: RawInput,
    dialogs: &TestDialogs,
) -> egui::PlatformOutput {
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(704., 620.))),
            ..input
        },
        |ui| window.draw(ui, dialogs),
    );
    // This test drives input without a GPU to consume texture updates.
    output.textures_delta.clear();
    assert!(!output.shapes.is_empty());
    output.platform_output
}

fn click(window: &mut Window, ctx: &Context, x: f32, y: f32) {
    click_with(window, ctx, x, y, &TestDialogs::default());
}

fn click_with(
    window: &mut Window,
    ctx: &Context,
    x: f32,
    y: f32,
    dialogs: &TestDialogs,
) -> egui::PlatformOutput {
    let pos = pos2(x, y);
    let mut output = egui::PlatformOutput::default();
    for pressed in [true, false] {
        let input = RawInput {
            events: vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ],
            ..Default::default()
        };
        output = draw_with(window, ctx, input, dialogs);
    }
    output
}

#[test]
fn instrument_edits_are_saved_without_a_module_and_reloaded_on_start() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.txt");
    let ctx = Context::default();
    view::configure(&ctx);
    let mut window = Window::new(Options::default());
    window.config_path = Some(path.clone());
    draw(&mut window, &ctx, RawInput::default());
    assert!(!path.exists());
    for (y, text) in [
        (401., "\"Banks/A = 2.sf2\""),
        (446., "Roms/MT-32 control.rom"),
        (491., "Samples/MT-32 PCM.rom"),
    ] {
        click(&mut window, &ctx, 200., y);
        draw(
            &mut window,
            &ctx,
            RawInput {
                events: vec![Event::Paste(text.into())],
                ..Default::default()
            },
        );
    }
    // Changing the active field saves the previous one. Closing the window
    // also saves edits when the last text box still has keyboard focus.
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("MT-32 control.rom")
    );
    drop(window);
    let mut loaded = Options::default();
    config::load(&mut loaded, &path).unwrap();
    assert_eq!(loaded.soundfont, Some(dir.path().join("Banks/A = 2.sf2")));
    assert_eq!(
        loaded.control_rom,
        Some(dir.path().join("Roms/MT-32 control.rom"))
    );
    assert_eq!(
        loaded.pcm_rom,
        Some(dir.path().join("Samples/MT-32 PCM.rom"))
    );
}

#[test]
fn idle_panel_shows_the_file_types_below_the_devices_at_minimum_width() {
    let ctx = Context::default();
    view::configure(&ctx);
    let mut window = Window::new(Options::default());
    for expanded in [false, true] {
        window.options.show_instruments = expanded;
        let size = vec2(618., 507. + view::source_height(expanded));
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), size)),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| window.draw(ui, &TestDialogs::default()));
        output.textures_delta.clear();
        let bounds = |part: &str| {
            output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text().contains(part) => {
                        Some(Rect::from_min_size(t.pos, t.galley.size()))
                    }
                    _ => None,
                })
                .unwrap()
        };
        let devices = bounds("AdLib");
        let modules = bounds("Song modules");
        assert_eq!(modules, bounds(".scc"));
        assert!(devices.bottom() < modules.top());
        assert!(modules.bottom() < bounds("Speed").top());
        assert!((modules.center().x - size.x / 2.).abs() < 1.);
        assert!(modules.left() >= 44. && modules.right() <= size.x - 44.);
        assert!(window.status().0.is_empty());
    }
}

#[test]
fn dropped_files_choose_compatible_outputs_and_require_their_resources() {
    let directory = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    view::configure(&ctx);
    let mut window = Window::new(Options::default());
    draw(&mut window, &ctx, RawInput::default());
    assert!(!window.can_play());
    for (device, engine) in [
        (2, Engine::AdLib),
        (4, Engine::Mt32),
        (8, Engine::SoundFont),
    ] {
        let path = directory.path().join(format!("device {device}.SCC"));
        fs::write(&path, fixture(device, 1, 0xf001, &[0x80, 60, 1])).unwrap();
        let input = RawInput {
            dropped_files: vec![Arc::new(DropFile(path.clone()))],
            ..Default::default()
        };
        draw(&mut window, &ctx, input);
        assert_eq!(window.options.file, path);
        assert_eq!(window.options.engine, engine);
        assert_eq!(window.can_play(), device == 2);
        assert_eq!(window.activity, vec![1.0]);
    }
    let previous = window.options.file.clone();
    let instrument = directory.path().join("instrument.scc");
    fs::write(&instrument, [0; 128]).unwrap();
    window.open(instrument, false);
    assert!(window.error && window.status().0.contains("no OSL1 header"));
    assert_eq!(window.options.file, previous);
    window.open(directory.path().join("missing.osl"), false);
    assert!(window.error);
    assert_eq!(window.options.file, previous);
}

#[test]
fn playback_menu_switches_from_a_system_port_to_the_scc_modules_synth() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.scc");
    for (device, engine, label) in [
        (4, Engine::Mt32, "MT-32 · ROM"),
        (8, Engine::SoundFont, "Sound Canvas · SF2"),
    ] {
        let ctx = Context::default();
        view::configure(&ctx);
        fs::write(&file, fixture(device, 1, 0xf001, &[0])).unwrap();
        let mut window = Window::new(Options {
            file: file.clone(),
            control_rom: Some("control.rom".into()),
            pcm_rom: Some("pcm.rom".into()),
            soundfont: Some("bank.sf2".into()),
            ..Default::default()
        });
        // Inject an already selected port without touching any MIDI hardware.
        window.options.engine = Engine::Midi;
        window.ports = vec!["Test port".into()];
        window.options.port = Some(0);
        draw(&mut window, &ctx, RawInput::default());
        assert!(window.status().0.contains(label));
        click(&mut window, &ctx, 540., 246.);
        draw(&mut window, &ctx, RawInput::default());
        click(&mut window, &ctx, 520., 285.);
        assert_eq!(window.options.engine, engine);
        assert!(window.options.port.is_none());
        assert!(window.can_play());
    }
}

#[test]
fn pause_resume_and_stop_buttons_control_the_active_job() {
    let ctx = Context::default();
    view::configure(&ctx);
    let mut window = Window::new(Options::default());
    let job = Job::start(|_| Ok(()));
    let control = job.control.clone();
    window.running = Some(job);
    draw(&mut window, &ctx, RawInput::default());
    click(&mut window, &ctx, 165., 561.);
    assert!(control.paused());
    click(&mut window, &ctx, 165., 561.);
    assert!(!control.paused());
    click(&mut window, &ctx, 281., 561.);
    assert!(control.stopped());
    control.pause(true);
    assert!(!control.paused());
    assert_eq!(window.elapsed, Duration::ZERO);
}

#[test]
fn measured_duration_counts_intro_once_and_includes_final_ticks() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("loop.osl");
    let raw = sequence(2, 1, &[(0xf001, &[0]), (0xf002, &[0, 0])], &[0, 1], 1);
    fs::write(&file, raw).unwrap();
    let mut window = Window::new(Options {
        file,
        passes: 2,
        ..Options::default()
    });
    let job = window.measuring.take().unwrap();
    let duration = job.handle.join().unwrap().unwrap().duration;
    assert!(duration.as_millis().abs_diff(300) <= 1);
    assert!(window.can_play());
    window.options.order = 1;
    window.select_song();
    let job = window.measuring.take().unwrap();
    assert!(
        job.handle
            .join()
            .unwrap()
            .unwrap()
            .duration
            .as_millis()
            .abs_diff(240)
            <= 1
    );
}

#[test]
fn a_failed_render_keeps_the_loaded_bank_available_for_retry() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("check.rld");
    fs::write(&file, fixture(4, 1, 0xf001, &[0])).unwrap();
    let mut window = Window::new(Options {
        file: file.clone(),
        control_rom: Some(dir.path().join("missing.rom")),
        pcm_rom: Some(dir.path().join("pcm.rom")),
        ..Options::default()
    });
    let out = dir.path().join("export.ogg");
    window.save_to(out.clone());
    assert!(window.saving.is_some());
    while !window.saving.as_ref().unwrap().handle.is_finished() {
        thread::yield_now();
    }
    window.poll();
    assert!(window.message.contains("control ROM"));
    assert_eq!(window.options.file, file);
    assert!(window.running.is_none());
    assert!(!out.exists());
}

fn window_with_bank(dir: &Path, id: u8) -> Window {
    let path = dir.join("song.osl");
    fs::write(&path, fixture(id, 1, 0xf004, &[0x80, 60, 1, 0, 0, 0])).unwrap();
    let mut window = Window::new(Options {
        file: path,
        clock: Clock::fixed(50.).unwrap(),
        passes: 100,
        ..Options::default()
    });
    finish_measure(&mut window);
    window
}

fn finish_measure(window: &mut Window) {
    while window
        .measuring
        .as_ref()
        .is_some_and(|job| !job.handle.is_finished())
    {
        thread::yield_now();
    }
    window.poll();
}

// A replacement worker waits for this job. Tests can inspect the new
// transport and cancel it before it can touch a real audio device.
fn hold_output(window: &mut Window) -> (Transport, std::sync::mpsc::Sender<()>) {
    let (release, waiting) = std::sync::mpsc::channel();
    let job = Job::start(move |_| {
        let _ = waiting.recv_timeout(Duration::from_secs(3));
        Ok(())
    });
    let control = job.control.clone();
    window.running = Some(job);
    (control, release)
}

#[test]
fn timeline_accepts_click_and_drag_and_paused_seek_does_not_resume() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    view::configure(&ctx);
    let mut window = window_with_bank(dir.path(), 2);
    draw(&mut window, &ctx, RawInput::default());
    assert_eq!(window.duration, Duration::from_secs(24));
    click(&mut window, &ctx, 198., 231.);
    assert_eq!(window.elapsed, Duration::from_secs(6));
    assert!(window.running.is_none());
    let button = |x, pressed| Event::PointerButton {
        pos: pos2(x, 220.),
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let events = |window: &mut Window, events| {
        draw(
            window,
            &ctx,
            RawInput {
                events,
                ..Default::default()
            },
        );
    };
    events(
        &mut window,
        vec![Event::PointerMoved(pos2(198., 220.)), button(198., true)],
    );
    events(&mut window, vec![Event::PointerMoved(pos2(506., 220.))]);
    assert_eq!(window.seeking, Some(Duration::from_secs(18)));
    assert_eq!(window.elapsed, Duration::from_secs(6));
    events(&mut window, vec![button(506., false)]);
    assert_eq!(window.elapsed, Duration::from_secs(18));
    let (control, release) = hold_output(&mut window);
    control.pause(true);
    click(&mut window, &ctx, 352., 230.);
    assert!(control.stopped());
    assert!(window.paused());
    let transport = &window.running.as_ref().unwrap().control;
    assert_eq!(transport.elapsed(), Duration::from_secs(12));
    assert_eq!(transport.preparation(), Some(0));
    transport.restoring(384, 512);
    assert_eq!(transport.preparation(), Some(75));
    transport.ready();
    assert_eq!(transport.preparation(), None);
    window.stop();
    release.send(()).unwrap();
    assert_eq!(window.elapsed, Duration::ZERO);
}

#[test]
fn dropping_a_new_song_releases_the_old_output_and_starts_at_zero() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    view::configure(&ctx);
    let mut window = window_with_bank(dir.path(), 2);
    let (previous, release) = hold_output(&mut window);
    window.elapsed = Duration::from_secs(10);
    let path = dir.path().join("another.adl");
    let drop_file = |path| RawInput {
        dropped_files: vec![Arc::new(DropFile(path))],
        ..Default::default()
    };
    draw(&mut window, &ctx, drop_file(path.clone()));
    assert!(window.error && !previous.stopped());
    fs::write(&path, fixture(2, 1, 0xf001, &[0])).unwrap();
    draw(&mut window, &ctx, drop_file(path.clone()));
    assert_eq!(window.options.file, path);
    assert!(previous.stopped());
    let next = &window.running.as_ref().unwrap().control;
    assert!(!next.stopped() && !next.paused());
    assert!(window.elapsed.is_zero());
    assert_eq!(window.activity, [0.]);
    window.stop();
    release.send(()).unwrap();
}

#[test]
fn preset_buttons_and_fractional_keyboard_entry_update_the_live_clock() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    view::configure(&ctx);
    let mut window = window_with_bank(dir.path(), 2);
    let (control, release) = hold_output(&mut window);
    draw(&mut window, &ctx, RawInput::default());
    for (x, expected) in [
        (328., Clock::Fixed(60000)),
        (260., Clock::Fixed(50000)),
        (192., Clock::Timer),
    ] {
        click(&mut window, &ctx, x, 291.);
        assert_eq!(control.take_clock(), Some(expected));
        finish_measure(&mut window);
        if expected == Clock::Fixed(60000) {
            assert_eq!(window.duration, Duration::from_secs(20));
        }
    }
    click(&mut window, &ctx, 415., 291.);
    draw(
        &mut window,
        &ctx,
        RawInput {
            events: vec![Event::Paste("37,5".into())],
            ..Default::default()
        },
    );
    click(&mut window, &ctx, 15., 291.);
    assert_eq!(control.take_clock(), Some(Clock::Fixed(37500)));
    assert!(!control.stopped());
    finish_measure(&mut window);
    assert_eq!(window.duration, Duration::from_secs(32));
    release.send(()).unwrap();
}

#[test]
fn hiding_and_reopening_the_sources_survives_relaunch() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    view::configure(&ctx);
    let path = dir.path().join("config.txt");
    let mut window = window_with_bank(dir.path(), 2);
    window.config_path = Some(path.clone());
    window.options.soundfont = Some(dir.path().join("own.sf2"));
    draw(&mut window, &ctx, RawInput::default());
    for (y, expected) in [(360., false), (495., true)] {
        click(&mut window, &ctx, 600., y);
        draw(&mut window, &ctx, RawInput::default());
        let mut next = Options::default();
        config::load(&mut next, &path).unwrap();
        assert_eq!(next.show_instruments, expected);
        assert_eq!(next.soundfont, window.options.soundfont);
    }
}

#[test]
fn save_as_converts_a_snapshot_during_playback_without_a_synth() {
    let dir = tempfile::tempdir().unwrap();
    let mut window = window_with_bank(dir.path(), 4);
    let (control, release) = hold_output(&mut window);
    assert!(!window.can_play());
    assert!(!window.can_save());
    window.format = "sc1";
    assert!(window.can_save());
    fs::write(&window.options.file, b"changed after opening").unwrap();
    let out = dir.path().join("new.SC1");
    window.save_to(dir.path().join("wrong.rld"));
    assert!(window.error && window.saving.is_none());
    window.save_to(out.clone());
    while !window.saving.as_ref().unwrap().handle.is_finished() {
        thread::yield_now();
    }
    window.poll();
    assert!(window.status().0.contains("1 of 1 instruments replaced"));
    assert!(!control.stopped());
    let saved = Module::parse(&fs::read(out).unwrap()).unwrap();
    assert_eq!(saved.device(), Device::SoundCanvas);
    assert_eq!(saved.songs(), window.module.as_ref().unwrap().songs());
    release.send(()).unwrap();
}

#[test]
fn idle_cursor_follows_the_same_tick_across_tempo_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tempo.osl");
    // Three 50 Hz ticks followed by three 100 Hz ticks.
    fs::write(&path, fixture(2, 1, 0xf002, &[0, 0x40, 15, 100])).unwrap();
    let mut window = Window::new(Options {
        file: path,
        clock: Clock::fixed(50.).unwrap(),
        ..Options::default()
    });
    finish_measure(&mut window);
    assert_eq!(window.duration, Duration::from_millis(120));
    window.seek(Duration::from_millis(50));
    window.set_clock(Clock::Timer);
    finish_measure(&mut window);
    assert!(window.duration.as_micros().abs_diff(90_000) < 20);
    assert!(window.elapsed.as_micros().abs_diff(50_000) < 50);
    window.seek(Duration::from_millis(75));
    window.set_clock(Clock::fixed(50.).unwrap());
    finish_measure(&mut window);
    assert!(window.elapsed.as_micros().abs_diff(90_000) < 50);
}

#[test]
fn keyboard_jumps_and_rewind_work_without_starting_playback() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    view::configure(&ctx);
    let mut window = window_with_bank(dir.path(), 2);
    draw(&mut window, &ctx, RawInput::default());
    for (key, seconds) in [
        (egui::Key::ArrowRight, 5),
        (egui::Key::ArrowRight, 10),
        (egui::Key::ArrowLeft, 5),
        (egui::Key::Home, 0),
        (egui::Key::ArrowLeft, 0),
    ] {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Default::default(),
        };
        draw(
            &mut window,
            &ctx,
            RawInput {
                events: vec![event(true), event(false)],
                ..Default::default()
            },
        );
        assert_eq!(window.elapsed, Duration::from_secs(seconds));
        assert!(window.running.is_none());
    }
}

#[test]
fn a_new_module_with_missing_instrument_files_keeps_the_old_device_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let mut window = window_with_bank(dir.path(), 2);
    let (control, release) = hold_output(&mut window);
    let file = dir.path().join("new.sc1");
    fs::write(&file, fixture(8, 1, 0xf001, &[0])).unwrap();
    window.open(file.clone(), false);
    assert!(control.stopped());
    release.send(()).unwrap();
    while window
        .running
        .as_ref()
        .is_some_and(|job| !job.handle.is_finished())
    {
        thread::yield_now();
    }
    window.poll();
    assert!(window.running.is_none());
    assert_eq!(window.options.file, file);
    assert_eq!(window.options.engine, Engine::SoundFont);
    assert!(window.status().0.contains("SoundFont"));
    window.format = "adl";
    assert!(window.can_save());
}

#[test]
fn open_file_selects_samples_and_the_path_row_copies_the_entire_unicode_path() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir
        .path()
        .join("test Ścieżki zapisane w bibliotece")
        .join("A long folder to exercise the path label");
    fs::create_dir_all(&folder).unwrap();
    let source = folder.join("Long filename with spaces and Unicode Łódź.sns");
    fs::write(&source, fixture(0x81, 1, 0xf001, &[0x80, 60, 1])).unwrap();
    let ctx = Context::default();
    view::configure(&ctx);
    let mut window = Window::new(Options::default());
    draw(&mut window, &ctx, RawInput::default());
    let dialogs = TestDialogs {
        open: Some(source.clone()),
        save: None,
    };
    click_with(&mut window, &ctx, 65., 290., &dialogs);
    finish_measure(&mut window);
    assert_eq!(window.options.engine, Engine::Snes);
    assert!(window.can_play() && window.can_save());
    assert!(window.status().0.is_empty());
    draw(&mut window, &ctx, RawInput::default());
    let copied = click_with(&mut window, &ctx, 124., 330., &dialogs);
    assert!(copied.commands.iter().any(|command| matches!(command,
        egui::OutputCommand::CopyText(path) if path == &source.to_string_lossy())));
    assert!(window.options.show_instruments);
    click(&mut window, &ctx, 60., 360.);
    assert!(!window.options.show_instruments);
    draw(&mut window, &ctx, RawInput::default());
    let copied = click_with(&mut window, &ctx, 138., 464., &dialogs);
    assert!(copied.commands.iter().any(|command| matches!(command,
        egui::OutputCommand::CopyText(path) if path == &source.to_string_lossy())));
    assert!(!window.options.show_instruments);
}

#[test]
fn picker_selections_are_saved_and_cancel_keeps_the_existing_settings() {
    let dir = tempfile::tempdir().unwrap();
    let config_file = dir.path().join("config.txt");
    let ctx = Context::default();
    view::configure(&ctx);
    let mut window = Window::new(Options::default());
    window.config_path = Some(config_file.clone());
    draw(&mut window, &ctx, RawInput::default());
    for (name, y) in [
        ("font.sf2", 401.),
        ("control.rom", 446.),
        ("samples.rom", 491.),
        ("new.sf2", 401.),
    ] {
        let path = dir.path().join(name);
        let dialogs = TestDialogs {
            open: Some(path),
            save: None,
        };
        click_with(&mut window, &ctx, 641., y, &dialogs);
        assert!(config_file.is_file());
    }
    click(&mut window, &ctx, 641., 446.);
    let mut loaded = Options::default();
    config::load(&mut loaded, &config_file).unwrap();
    assert_eq!(loaded.soundfont, Some(dir.path().join("new.sf2")));
    assert_eq!(loaded.control_rom, Some(dir.path().join("control.rom")));
    assert_eq!(loaded.pcm_rom, Some(dir.path().join("samples.rom")));
    window.config_path = Some(dir.path().join("missing/config.txt"));
    window.paths_changed = true;
    window.save_paths();
    assert!(window.error && window.status().0.contains("Cannot save"));
}

#[test]
fn save_dialog_completes_extensions_and_never_implicitly_overwrites() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    view::configure(&ctx);
    let mut window = window_with_bank(dir.path(), 0x81);
    let target = dir.path().join("new module");
    let dialogs = TestDialogs {
        open: None,
        save: Some(target.clone()),
    };
    let converted = target.with_extension("adl");
    window.format = "adl";
    draw(&mut window, &ctx, RawInput::default());
    assert!(window.status().0.contains("Save all songs"));
    click_with(&mut window, &ctx, 625., 562., &dialogs);
    assert!(window.status().0.contains("Converting all songs"));
    while !window.saving.as_ref().unwrap().handle.is_finished() {
        thread::yield_now();
    }
    window.poll();
    assert!(window.status().0.contains("1 of 1 instruments replaced"));
    let data = fs::read(&converted).unwrap();
    assert_eq!(Module::parse(&data).unwrap().device(), Device::AdLib);
    click_with(&mut window, &ctx, 625., 562., &dialogs);
    assert!(window.error && window.saving.is_none());
    assert_eq!(fs::read(&converted).unwrap(), data);
    window.format = "ogg";
    window.notice("", false);
    click(&mut window, &ctx, 625., 562.);
    assert!(window.saving.is_none() && !window.error);
    window.saving = Some(Job::start(|control| {
        while !control.stopped() {
            thread::sleep(Duration::from_millis(1));
        }
        Err("export cancelled".into())
    }));
    assert!(window.status().0.contains("Exporting OGG"));
    draw(&mut window, &ctx, RawInput::default());
    click(&mut window, &ctx, 625., 562.);
    assert!(window.saving.as_ref().unwrap().control.stopped());
    while !window.saving.as_ref().unwrap().handle.is_finished() {
        thread::yield_now();
    }
    window.poll();
    assert_eq!(window.status().0, "Save cancelled");
}

#[test]
fn errors_and_empty_songs_report_the_reason_without_changing_the_device() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    view::configure(&ctx);
    let path = dir.path().join("test.sns");
    let mut w = Window::new(Options::default());
    w.measure();
    w.seek(Duration::from_secs(2));
    w.play_from(false);
    w.save_to(dir.path().join("test.ogg"));
    assert!(w.running.is_none() && w.saving.is_none());
    for (id, message) in [
        (0x81, "no notes"),
        (0x82, "unsupported instrument"),
        (4, "both MT-32"),
    ] {
        fs::write(&path, fixture(id, 1, 0xf001, &[0])).unwrap();
        w.open(path.clone(), false);
        draw(&mut w, &ctx, RawInput::default());
        assert!(w.status().0.contains(message), "{}", w.status().0);
    }
    w.options.pcm_rom = Some(dir.path().join("PCM.ROM"));
    assert!(w.status().0.contains("control ROM"));
    w.options.control_rom = Some(dir.path().join("CONTROL.ROM"));
    draw(&mut w, &ctx, RawInput::default());
    click(&mut w, &ctx, 63., 559.);
    assert!(w.running.is_some());
    while !w.running.as_ref().unwrap().handle.is_finished() {
        thread::yield_now();
    }
    w.poll();
    assert!(w.error && w.status().0.contains("Cannot read MT-32"));
    w.options.order = 1;
    w.open(path.clone(), true);
    assert!(w.error && w.status().0.contains("outside"));
    w.options.engine = Engine::AdLib;
    w.options.order = 0;
    w.open(path, true);
    assert!(w.status().0.contains("compatible"));
}

#[test]
fn desktop_startup_reading_settings_sets_the_window_size_and_handles_errors() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.txt");
    let (open, expanded) = prepare(Options::default(), path.clone());
    assert!(open.options.show_instruments);
    let icon = expanded.viewport.icon.as_ref().unwrap();
    assert_eq!(icon.rgba.len(), 64 * 64 * 4);
    fs::write(&path, "osl_show_instruments=false\n").unwrap();
    let (closed, collapsed) = prepare(Options::default(), path.clone());
    assert!(!closed.options.show_instruments);
    let delta = expanded.viewport.inner_size.unwrap() - collapsed.viewport.inner_size.unwrap();
    assert_eq!(delta, vec2(0., view::source_height(true)));
    assert_eq!(
        expanded.viewport.min_inner_size.unwrap() - collapsed.viewport.min_inner_size.unwrap(),
        delta
    );
    fs::write(&path, [0xff]).unwrap();
    let (window, _) = prepare(Options::default(), path);
    assert!(window.error && window.status().0.contains("Cannot read"));
}

#[test]
fn midi_port_refresh_handles_enumeration_failure_and_explicit_choices() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window_with_bank(dir.path(), 8);
    w.options.engine = Engine::Midi;
    w.set_ports(Err("MIDI unavailable".into()));
    assert!(w.ports.is_empty() && w.error && !w.can_play());
    let ctx = Context::default();
    view::configure(&ctx);
    draw(&mut w, &ctx, RawInput::default());
    let names = vec![
        "USB MIDI".to_owned(),
        "Microsoft GS Wavetable Synth".to_owned(),
    ];
    w.set_ports(Ok(names.clone()));
    assert_eq!(w.options.port, Some(1));
    assert!(w.can_play());
    w.options.port = Some(0);
    w.set_ports(Ok(names));
    assert_eq!(w.options.port, Some(0));
    w.set_ports(Ok(Vec::new()));
    assert!(!w.can_play());
}

#[test]
fn end_position_tracks_clock_changes_and_stop_and_play_rewind() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = window_with_bank(dir.path(), 4);
    w.set_clock(w.options.clock);
    assert!(w.measuring.is_none());
    let (control, release) = hold_output(&mut w);
    w.seek(w.duration + Duration::from_secs(3));
    assert!(control.stopped());
    release.send(()).unwrap();
    while !w.running.as_ref().unwrap().handle.is_finished() {
        thread::yield_now();
    }
    w.poll();
    w.set_clock(Clock::fixed(60.).unwrap());
    finish_measure(&mut w);
    assert_eq!(w.elapsed, w.duration);
    w.options.control_rom = Some(dir.path().join("no.rom"));
    w.options.pcm_rom = Some(dir.path().join("none.rom"));
    w.play_or_pause();
    assert!(w.elapsed.is_zero());
    assert!(w.running.is_some());
    w.stop();
    w.running.take().unwrap().cancel();

    let (_, release) = hold_output(&mut w);
    release.send(()).unwrap();
    while !w.running.as_ref().unwrap().handle.is_finished() {
        thread::yield_now();
    }
    w.poll();
    assert_eq!(w.elapsed, w.duration);
    w.stop();
    assert!(w.elapsed.is_zero());
}

#[test]
fn a_worker_panic_becomes_a_status_message_and_closing_cancels_pending_saves() {
    let mut window = Window::new(Options::default());
    window.measuring = Some(Job::start(|_| panic!("worker interrupted")));
    finish_measure(&mut window);
    assert!(window.error && window.status().0.contains("worker failed"));
    let job = Job::start(|control| {
        while !control.stopped() {
            thread::sleep(Duration::from_millis(1));
        }
        Err("cancelled".into())
    });
    let control = job.control.clone();
    window.saving = Some(job);
    drop(window);
    assert!(control.stopped());
}
