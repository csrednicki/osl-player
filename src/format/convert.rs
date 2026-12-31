//! Write a single-device bank, leaving song data in its original encoding.
pub(super) mod legacy;
mod voices;

use super::{Definition, Device, Module, Reader, Result, invalid};

#[derive(Debug)]
pub struct Conversion {
    /// A complete, unrelocated OSL1 module.
    pub bytes: Vec<u8>,
    /// Occupied slots, including those with an exact definition.
    pub instruments: usize,
    /// Slots for which a new approximation was needed.
    pub replaced: usize,
    /// Occupied slots outside the target's programmable range.
    pub out_of_range: usize,
}

/// Builder for both conversion and import. All slots keep their original indices.
struct Writer {
    result: Conversion,
    target: Device,
    table: usize,
    minimum: usize,
    length: usize,
    limit: usize,
}

impl Writer {
    fn new(mut bytes: Vec<u8>, table: usize, target: Device) -> Result<Self> {
        // Only part of a padded FM or Sound Canvas payload is programmed.
        let (id, minimum, length, limit) = match target {
            Device::AdLib => (2, 11, 16, 100),
            Device::Mt32 => (4, 244, 244, 64),
            Device::SoundCanvas => (8, 3, 128, 100),
            Device::Snes | Device::Other(_) => {
                return Err(invalid(7, "unsupported conversion target"));
            }
        };
        bytes[7] = id;
        Ok(Self {
            result: Conversion {
                bytes,
                instruments: 0,
                replaced: 0,
                out_of_range: 0,
            },
            target,
            table,
            minimum,
            length,
            limit,
        })
    }

    fn instrument(&mut self, index: usize, def: &Definition<'_>) -> Result<()> {
        self.result.instruments += 1;
        self.result.out_of_range += usize::from(index >= self.limit);
        let data = if def.device() == self.target && def.data.len() >= self.minimum {
            let mut data = vec![0; self.length];
            let copied = self.length.min(def.data.len());
            data[..copied].copy_from_slice(&def.data[..copied]);
            data
        } else {
            self.result.replaced += 1;
            voices::substitute(def, self.target)?
        };
        let out = &mut self.result.bytes;
        let new_ptr = out.len();
        write_pointer(out, self.table + 4 * index, new_ptr)?;
        write_definition(out, def, out[7], &data);
        Ok(())
    }
}

impl Module {
    /// Identify an older song by its header, independently of its extension.
    pub fn legacy_format(bytes: &[u8]) -> Option<&'static str> {
        legacy::Layout::detect(bytes).map(|layout| layout.name())
    }

    /// Convert every song in a module. Reading the original bytes lets the
    /// writer select alternate definitions and preserve pattern packing.
    pub fn convert(bytes: &[u8], target: Device) -> Result<Conversion> {
        if let Some(layout) = legacy::Layout::detect(bytes) {
            let result = layout.import(bytes, Some(target))?;
            Self::parse(&result.bytes)?;
            return Ok(result);
        }
        let source = Self::parse(bytes)?;
        let file = Reader(bytes);
        let table = 74 + source.songs.len() * 4;
        let header = bytes[..table + source.instruments.len() * 4].to_vec();
        let mut writer = Writer::new(header, table, target)?;
        for (index, slot) in source.instruments.iter().enumerate() {
            if slot.is_none() {
                continue;
            }
            let ptr = file.pointer(table + 4 * index)?;
            let mut def = file.definition(ptr, target)?;
            if def.device() != target {
                def = file.definition(ptr, source.device())?;
            }
            writer.instrument(index, &def)?;
        }
        file.relocate_songs(&source, &mut writer.result.bytes)?;
        // Validate the actual serialized result before publishing a file.
        let check = Self::parse(&writer.result.bytes)?;
        if check.songs != source.songs
            || check.device() != target
            || check.instruments() != source.instruments()
        {
            return Err(invalid(0, "converted module did not round-trip"));
        }
        Ok(writer.result)
    }
}

fn write_pointer(bytes: &mut [u8], offset: usize, value: usize) -> Result<()> {
    let value = u32::try_from(value).map_err(|_| invalid(offset, "module too large"))?;
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    Ok(())
}

fn write_definition(out: &mut Vec<u8>, def: &Definition<'_>, id: u8, data: &[u8]) {
    let len = data.len() as u32;
    out.extend((42 + len).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(6u32.to_le_bytes());
    let start = out.len();
    out.extend(def.header);
    out[start + 26] = id;
    out.extend(len.to_le_bytes());
    out.extend(data);
}

impl Reader<'_> {
    fn relocate_songs(&self, source: &Module, out: &mut Vec<u8>) -> Result<()> {
        // Copy the entire song area once. Shared patterns, gaps, packed
        // legacy tails and extension bytes then survive without re-encoding.
        let mut base = self.0.len();
        for (i, song) in source.songs.iter().enumerate() {
            let at = self.pointer(72 + i * 4)?;
            base = base.min(at);
            for j in 0..song.patterns() {
                base = base.min(self.pointer(at + 336 + j * 4)?);
            }
        }
        let start = out.len();
        start
            .checked_add(self.0.len() - base)
            .filter(|&n| u32::try_from(n).is_ok())
            .ok_or(invalid(base, "module too large"))?;
        out.extend(&self.0[base..]);
        let relocate = |ptr: usize| start + (ptr - base);
        for (i, song) in source.songs.iter().enumerate() {
            let ptr = 72 + i * 4;
            let old = self.pointer(ptr)?;
            write_pointer(out, ptr, relocate(old))?;
            for j in 0..song.patterns() {
                let at = old + 336 + j * 4;
                write_pointer(out, relocate(at), relocate(self.pointer(at)?))?;
            }
        }
        Ok(())
    }
}

#[cfg(all(test, target_pointer_width = "64"))]
mod tests {
    use super::*;

    #[test]
    fn relocation_rejects_an_offset_that_does_not_fit_in_the_file_format() {
        let mut bytes = [0; 8];
        write_pointer(&mut bytes, 2, u32::MAX as usize).unwrap();
        let before = bytes;
        let error = write_pointer(&mut bytes, 2, u32::MAX as usize + 1).unwrap_err();
        assert_eq!(error.offset, 2);
        assert_eq!(bytes, before);
    }
}
