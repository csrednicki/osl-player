fn word(bytes: &mut [u8], p: usize, n: usize) {
    bytes[p..p + 2].copy_from_slice(&(n as u16).to_le_bytes());
}
pub fn offset(bytes: &mut [u8], p: usize, n: usize) {
    bytes[p..p + 4].copy_from_slice(&(n as u32).to_le_bytes());
}

// One instrument, song and pattern.
pub fn fixture(device: u8, channels: u8, flags: u16, cells: &[u8]) -> Vec<u8> {
    sequence(device, channels, &[(flags, cells)], &[0], 0)
}

pub fn sequence(
    device: u8,
    channels: u8,
    patterns: &[(u16, &[u8])],
    orders: &[u8],
    restart: u8,
) -> Vec<u8> {
    let patch = 82;
    let length = match device {
        2 => 16,
        4 => 244,
        0x81 => 8 + 9 * 2,
        _ => 128,
    };
    let song = patch + 46 + length;
    let mut bytes = vec![0; song + 336 + 4 * patterns.len()];
    bytes[..6].copy_from_slice(b"OSL1\x00\x01");
    bytes[7] = 4;
    bytes[38] = 1;
    bytes[40..44].copy_from_slice(b"test");
    offset(&mut bytes, 72, song);
    bytes[76] = 1;
    offset(&mut bytes, 78, patch);
    offset(&mut bytes, patch, 42 + length);
    // One instrument definition, stored six bytes into the record.
    word(&mut bytes, patch + 4, 1);
    offset(&mut bytes, patch + 6, 6);
    bytes[patch + 35] = 127;
    bytes[patch + 36] = device;
    offset(&mut bytes, patch + 42, length);
    if device == 0x81 {
        // Unit pitch, immediate attack, looping BRR with both polarities.
        bytes[7] = device;
        bytes[128..136].copy_from_slice(&[0, 0, 0, 16, 0xff, 0xe0, 0, 0]);
        bytes[136] = 0xa0;
        bytes[137..145].fill(0x56);
        bytes[145] = 0xa3;
        bytes[146..154].fill(0xba);
    }
    bytes[song + 16] = restart;
    bytes[song + 18] = channels;
    word(&mut bytes, song + 20, orders.len());
    bytes[song + 22..song + 38].fill(127);
    bytes[song + 42] = 50;
    bytes[song + 44] = 3;
    word(&mut bytes, song + 78, patterns.len());
    bytes[song + 80..song + 80 + orders.len()].copy_from_slice(orders);
    for (index, &(flags, cells)) in patterns.iter().enumerate() {
        let block = bytes.len();
        offset(&mut bytes, song + 336 + 4 * index, block);
        bytes.extend([0, 0]);
        bytes.extend(flags.to_le_bytes());
        if flags & 0x8000 != 0 {
            bytes.extend([channels, 0]);
        }
        bytes.extend(cells);
        let len = bytes.len() - block - 2;
        word(&mut bytes, block, len);
    }
    bytes
}
