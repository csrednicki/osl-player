use super::{
    Device, Engine, Module, Options, Result, Transport,
    render::{BLOCK, RATE, Renderer},
};
use std::{
    fs,
    io::{Read, Seek, Write},
    path::Path,
    process::{Command, Stdio},
    sync::Arc,
};

fn output_format(path: &Path) -> Result<(&'static str, &'static str, &'static str)> {
    let ext = path.extension().unwrap_or_default();
    if ext.eq_ignore_ascii_case("ogg") {
        Ok(("ogg", "libvorbis", "5"))
    } else if ext.eq_ignore_ascii_case("mp3") {
        Ok(("mp3", "libmp3lame", "2"))
    } else {
        Err("choose an output filename ending in .ogg or .mp3".into())
    }
}

pub(super) fn module_device(extension: &str) -> Option<Device> {
    match extension.to_ascii_lowercase().as_str() {
        "adl" => Some(Device::AdLib),
        "rld" => Some(Device::Mt32),
        "sc1" => Some(Device::SoundCanvas),
        _ => None,
    }
}

pub(super) fn target(path: &Path) -> Option<Device> {
    module_device(path.extension()?.to_str()?)
}

fn destination(options: &Options) -> Result<&Path> {
    let path = options.output.as_deref().ok_or("missing output path")?;
    if path.try_exists()? {
        if fs::canonicalize(path)? == fs::canonicalize(&options.file)? {
            return Err("the export would replace the input module".into());
        }
        if !options.overwrite {
            return Err(format!(
                "{} already exists. Choose another filename or use --overwrite.",
                path.display()
            )
            .into());
        }
    }

    Ok(path)
}

fn temporary(path: &Path) -> Result<tempfile::NamedTempFile> {
    let directory = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok(tempfile::Builder::new()
        .prefix(".osl-player-")
        .tempfile_in(directory)
        .map_err(|e| format!("Cannot create an export in {}: {e}", directory.display()))?)
}

fn publish(pending: tempfile::TempPath, path: &Path, overwrite: bool) -> Result<()> {
    if overwrite {
        pending.persist(path)?;
    } else {
        pending.persist_noclobber(path)?;
    }
    Ok(())
}

pub(super) fn save_module(raw: &[u8], options: &Options, control: &Transport) -> Result<String> {
    let path = destination(options)?;
    let device = target(path).ok_or("choose a filename ending in .adl, .rld or .sc1")?;
    let converted = Module::convert(raw, device)?;
    let mut pending = temporary(path)?;
    pending.write_all(&converted.bytes)?;
    pending.flush()?;
    if control.stopped() {
        return Err("conversion cancelled".into());
    }
    publish(pending.into_temp_path(), path, options.overwrite)?;
    let warning = if converted.out_of_range == 0 {
        String::new()
    } else {
        format!("  ·  {} outside device limits", converted.out_of_range)
    };
    Ok(format!(
        "{} of {} instruments replaced{warning}  ·  Saved {}",
        converted.replaced,
        converted.instruments,
        path.display()
    ))
}

pub(super) fn encode(
    module: Arc<Module>,
    options: &Options,
    engine: Engine,
    control: &Transport,
) -> Result<()> {
    let path = destination(options)?;
    let (container, codec, quality) = output_format(path)?;
    let song = &module.songs()[options.song];
    let title = if song.title().is_empty() {
        module.title()
    } else {
        song.title()
    };
    let mut command = Command::new("ffmpeg");
    command
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-f",
            "f32le",
            "-ar",
        ])
        .arg(RATE.to_string())
        .args([
            "-ac", "2", "-i", "pipe:0", "-c:a", codec, "-q:a", quality, "-f", container,
        ]);
    if !title.is_empty() {
        command.arg("-metadata").arg(format!("title={title}"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut renderer = Renderer::new(module, options, engine)?;
    if control.stopped() {
        return Err("export cancelled".into());
    }
    // A seekable file allows FFmpeg to finalize the MP3 duration header.
    // Keep it on the destination volume for an atomic rename on success.
    let pending = temporary(path)?.into_temp_path();
    let mut errors = tempfile::tempfile()?;
    let mut child = command
        .arg("-y")
        .arg(&pending)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(errors.try_clone()?)
        .spawn()
        .map_err(|e| format!("Could not start FFmpeg. Check that ffmpeg is on PATH. {e}"))?;
    let mut stdin = child.stdin.take().expect("piped FFmpeg input");
    let result = write_pcm(&mut renderer, &mut stdin, control);
    drop(stdin);
    if control.stopped() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    if control.stopped() {
        return Err("export cancelled".into());
    }
    if !status.success() {
        errors.rewind()?;
        let mut message = Vec::new();
        errors.take(8192).read_to_end(&mut message)?;
        return Err(format!(
            "FFmpeg failed ({status}): {}",
            String::from_utf8_lossy(&message).trim()
        )
        .into());
    }
    result?;
    if renderer.rendered == 0 || fs::metadata(&pending)?.len() == 0 {
        return Err("no audio to export".into());
    }
    publish(pending, path, options.overwrite)
}

fn write_pcm(renderer: &mut Renderer, out: &mut impl Write, control: &Transport) -> Result<()> {
    let mut frames = [[0.0; 2]; BLOCK];
    let mut bytes = [0; BLOCK * 8];
    while !control.stopped() {
        let count = renderer.read(&mut frames);
        if count == 0 {
            break;
        }
        for (sample, dest) in frames[..count]
            .iter()
            .flatten()
            .zip(bytes.as_chunks_mut::<4>().0)
        {
            dest.copy_from_slice(&sample.to_le_bytes());
        }
        out.write_all(&bytes[..count * 8])?;
        control.update(renderer.rendered);
    }
    out.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::common::fixture;

    #[test]
    fn pipe_writes_only_the_selected_time() {
        let module = Arc::new(Module::parse(&fixture(2, 1, 0xf001, &[0])).unwrap());
        let opts = Options {
            passes: 50,
            seconds: Some(1),
            ..Options::default()
        };
        let mut renderer = Renderer::new(module, &opts, Engine::AdLib).unwrap();
        let control = Transport::default();
        let mut bytes = Vec::new();
        write_pcm(&mut renderer, &mut bytes, &control).unwrap();
        assert_eq!(bytes.len(), RATE as usize * 8);
        assert_eq!(control.elapsed(), std::time::Duration::from_secs(1));
    }

    #[test]
    fn cancellation_stops_encoding_after_the_current_block() {
        struct StopOnWrite(Transport);
        impl Write for StopOnWrite {
            fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                self.0.stop();
                Ok(data.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let module = Arc::new(Module::parse(&fixture(2, 1, 0xf001, &[0])).unwrap());
        let mut renderer = Renderer::new(module, &Options::default(), Engine::AdLib).unwrap();
        let control = Transport::default();
        write_pcm(&mut renderer, &mut StopOnWrite(control.clone()), &control).unwrap();
        assert!(control.stopped());
        assert_eq!(renderer.rendered, BLOCK as u64);
    }

    #[test]
    fn extension_selects_the_container_and_encoder() {
        assert_eq!(
            output_format(Path::new("track.OGG")).unwrap().1,
            "libvorbis"
        );
        assert_eq!(
            output_format(Path::new("track.Mp3")).unwrap().1,
            "libmp3lame"
        );
        assert!(output_format(Path::new("track.wav")).is_err());
    }
}

#[cfg(test)]
mod protected_output {
    use super::*;
    use crate::app::common::fixture;

    #[test]
    fn cancelled_saves_do_not_touch_existing_files_or_require_an_encoder() {
        let dir = tempfile::tempdir().unwrap();
        let data = fixture(0x81, 1, 0xf001, &[0x80, 60, 1]);
        let original = dir.path().join("original.sns");
        fs::write(&original, &data).unwrap();
        let existing = dir.path().join("saved.sc1");
        fs::write(&existing, b"original").unwrap();
        let mut options = Options {
            output: Some(existing.clone()),
            file: original,
            overwrite: true,
            ..Options::default()
        };
        let control = Transport::default();
        control.stop();
        assert_eq!(
            save_module(&data, &options, &control)
                .unwrap_err()
                .to_string(),
            "conversion cancelled"
        );
        assert_eq!(fs::read(&existing).unwrap(), b"original");
        options.output = Some(dir.path().join("music.mp3"));
        let module = Arc::new(Module::parse(&data).unwrap());
        assert_eq!(
            encode(module, &options, Engine::Snes, &control)
                .unwrap_err()
                .to_string(),
            "export cancelled"
        );
        options.output = Some(dir.path().join("missing/other.adl"));
        let failure = save_module(&data, &options, &Transport::default()).unwrap_err();
        assert!(failure.to_string().contains("Cannot create"));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
