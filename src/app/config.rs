//! Instrument paths are local to the directory containing the executable.
use super::{Options, Result, render};
#[cfg(feature = "gui")]
use std::io::Write;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

const SOUNDFONT: &str = "osl_soundfont";
const CONTROL: &str = "osl_mt32_control";
const PCM: &str = "osl_mt32_pcm";
const VISIBLE: &str = "osl_show_instruments";

pub(super) fn location() -> io::Result<PathBuf> {
    Ok(env::current_exe()?.with_file_name("config.txt"))
}

fn read(path: &Path) -> io::Result<String> {
    match fs::read_to_string(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        other => other,
    }
}

fn setting(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.trim_start_matches('\u{feff}').split_once('=')?;
    let key = key.trim();
    matches!(key, SOUNDFONT | CONTROL | PCM | VISIBLE)
        .then_some((key, value.trim().trim_matches('"')))
}

pub(super) fn load(options: &mut Options, path: &Path) -> Result<()> {
    if let Some(directory) = options.roms.take() {
        let (control, pcm) = render::find_roms(&directory)?;
        options.control_rom = Some(control);
        options.pcm_rom = Some(pcm);
    }

    let data = read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    let directory = path.parent().unwrap_or(Path::new("."));
    #[cfg(feature = "gui")]
    if let Some((_, value)) = data
        .lines()
        .rev()
        .filter_map(setting)
        .find(|(k, _)| *k == VISIBLE)
    {
        options.show_instruments = !matches!(value, "false" | "0");
    }
    for (key, field) in [
        (SOUNDFONT, &mut options.soundfont),
        (CONTROL, &mut options.control_rom),
        (PCM, &mut options.pcm_rom),
    ] {
        // Command-line arguments use the working directory. Saved paths use
        // the executable directory even when launched from a shortcut.
        if let Some(path) = field {
            *path = std::path::absolute(&*path)?;
        } else if let Some((_, value)) = data
            .lines()
            .rev()
            .filter_map(setting)
            .find(|(k, _)| *k == key)
            && !value.is_empty()
        {
            *field = Some(directory.join(value));
        }
    }
    Ok(())
}

#[cfg(feature = "gui")]
pub(super) fn save(options: &Options, path: &Path) -> Result<()> {
    let data = read(path)?;
    let directory = path.parent().unwrap_or(Path::new("."));
    let newline = if data.contains("\r\n") { "\r\n" } else { "\n" };
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    // Read again at save time so other programs can change their own keys.
    for line in data.lines().filter(|line| setting(line).is_none()) {
        write!(temporary, "{line}{newline}")?;
    }
    for (key, value) in [
        (SOUNDFONT, &options.soundfont),
        (CONTROL, &options.control_rom),
        (PCM, &options.pcm_rom),
    ] {
        let file = value.as_deref().unwrap_or(Path::new(""));
        // Files carried in the same folder can move with the player.
        let text = file
            .strip_prefix(directory)
            .unwrap_or(file)
            .to_str()
            .ok_or("The selected file path is not valid UTF-8")?;
        if text.contains(['\r', '\n']) {
            return Err("File paths must fit on one line".into());
        }
        write!(temporary, "{key}={text}{newline}")?;
    }
    write!(temporary, "{VISIBLE}={}{newline}", options.show_instruments)?;
    temporary.flush()?;
    temporary.persist(path)?;
    Ok(())
}

#[cfg(all(test, feature = "gui"))]
mod tests {
    use super::*;

    #[test]
    fn paths_survive_reopening_and_leave_unrelated_settings_intact() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.txt");
        let game = "version=dos\r\nlanguage=it\r\nmusic_volume=37\r\n";
        fs::write(&path, format!("{game}osl_soundfont=old.sf2\r\n")).unwrap();
        let options = Options {
            soundfont: Some("Other/Synth = 1.sf2".into()),
            control_rom: Some("Firmware/control.rom".into()),
            pcm_rom: Some("Samples/pcm.rom".into()),
            ..Options::default()
        };
        save(&options, &path).unwrap();
        save(&options, &path).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.starts_with(game));
        assert_eq!(saved.matches("osl_soundfont=").count(), 1);
        assert!(!saved.contains("old.sf2"));

        let mut loaded = Options::default();
        load(&mut loaded, &path).unwrap();
        assert_eq!(
            loaded.soundfont,
            Some(directory.path().join("Other/Synth = 1.sf2"))
        );
        assert_eq!(
            loaded.control_rom,
            Some(directory.path().join("Firmware/control.rom"))
        );
        assert_eq!(
            loaded.pcm_rom,
            Some(directory.path().join("Samples/pcm.rom"))
        );

        loaded.soundfont = None;
        save(&loaded, &path).unwrap();
        let mut next = Options {
            pcm_rom: Some("override.rom".into()),
            ..Options::default()
        };
        load(&mut next, &path).unwrap();
        assert_eq!(next.soundfont, None);
        assert_eq!(
            next.pcm_rom,
            Some(std::path::absolute("override.rom").unwrap())
        );
        assert!(
            !fs::read_to_string(&path)
                .unwrap()
                .contains(&directory.path().display().to_string())
        );
        assert_eq!(next.control_rom, loaded.control_rom);
    }

    #[test]
    fn configuration_follows_the_program_and_failed_updates_leave_it_untouched() {
        let exe = env::current_exe().unwrap();
        assert_eq!(
            location().unwrap(),
            exe.parent().unwrap().join("config.txt")
        );
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.txt");
        fs::write(&path, "version=dos\n").unwrap();
        let options = Options {
            pcm_rom: Some("pcm\nbad=1".into()),
            ..Options::default()
        };
        assert!(save(&options, &path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "version=dos\n");
    }
}
