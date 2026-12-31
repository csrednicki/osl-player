# OSL1 version 1.00

The player reads unrelocated OSL1 data. Offsets below are decimal unless
prefixed with `0x`. Multibyte fields are little-endian. File pointers are
32-bit byte offsets from the start of the module.

## File and song directories

The file begins with the four bytes `OSL1`, a 16-bit version `0x0100`,
a zero relocation flag and a device hint. A 16-bit song count is at offset
38, followed by a 32-byte title and the song pointers at 72. The song
count must be between 1 and 256. The instrument directory follows the
song pointers. It holds a 16-bit slot count of up to 256 and one pointer
per slot. A null instrument pointer denotes an empty slot.

| Song offset | Field |
|---|---|
| 0 | 16-byte title |
| 16 | 16-bit restart order, or `0xffff` to stop |
| 18 | 16-bit channel count, 1 through 16 |
| 20 | 16-bit order count, 1 through 256 |
| 22 | Sixteen one-byte channel levels |
| 42 | 16-bit timer rate in Hz |
| 44 | Ticks per row, one byte |
| 46 | Transposition, one byte |
| 78 | 16-bit pattern count, 1 through 256 |
| 80 | Order list, one byte per pattern index |
| 336 | Pattern pointer table |

The playback cursor advances on the first tick of a row. A pass ends
after the last row's remaining ticks. A jump to a later restart order
can leave an introductory section outside subsequent passes.

## Instruments and outputs

Each record begins with a 32-bit body size. The body starts with a
16-bit variant count followed by four bytes per definition. Read each
descriptor as two words. The first word plus 16 times the second word
is the definition offset from the body start. A single variant usually
starts at 6. In two-variant records the observed offsets are 10 and 290,
with the second pointer encoded as words 2 and 18.

| Definition offset | Field |
|---|---|
| 0 | 20-byte instrument name |
| 20 | Four metadata bytes including fine tuning |
| 24 | Signed transposition in semitones |
| 25 | Level ceiling |
| 26 | Device ID |
| 32 | 32-bit payload length |
| 36 | Device payload |

The first populated slot determines the active device. When a slot
offers multiple definitions, the player prefers the active device or the
file hint before the first selection. An empty bank can advance silently.

| ID | Device | Payload |
|---|---|---|
| 2 | AdLib | 16 bytes with two five-byte operator settings and feedback |
| 4 | MT-32 | 244 bytes with eight patch bytes, four common bytes and four 58-byte partials |
| 8 | Sound Canvas | 128 bytes starting with rhythm, bank and program |
| 129 (`0x81`) | SNES | Eight-byte sample header and BRR stream |

Other IDs can be inspected. MIDI data bytes stay within seven bits.
MT-32 timbre uploads are limited to 64 slots. AdLib pitch slides cover
keys 12 through 107, with fixed register pairs outside this range.
`Module::diagnostics()` reports missing instrument references,
out-of-range MT-32 programs and unavailable timbre slots.

### SNES samples

The `.sns` and `.med` extensions can both contain OSL1 instruments with ID
`0x81`. The sample header is relative to the beginning of the device payload.

| Byte | Field |
|---|---|
| 0–1 | Loop offset in bytes from the start of the BRR stream |
| 2–3 | Pitch, with `0x1000` corresponding to the 32 kHz DSP rate |
| 4–5 | Attack, decay, sustain level and sustain rate |
| 6 | Gain when ADSR is disabled |
| 7 | Echo send enable |
| 8 onward | BRR blocks of nine bytes each |

Each block yields 16 signed samples. The four predictors use fixed-point
arithmetic and carry their history across loop boundaries. The last block
has its end bit set. Only looping samples need a block-aligned loop offset.
An offset in a one-shot sample may be unaligned and is ignored.

The sampler uses eight voices, with separate track levels, stereo pan
and pitch slides. It applies the stored pitch at middle C, then scales it
in semitones. That reference key is inferred. The four-point interpolation
uses a cubic B-spline approximation. The synthesizer runs at 32 kHz and
resamples its stereo mix to 48 kHz. It does not emulate DSP cycle timing.

| Extended command | Effect |
|---|---|
| `0x80`–`0x87` | Signed coefficients for the eight echo filter taps |
| `0x88` | Reset the filter to direct output |
| `0x89` | Signed echo volume |
| `0x8a` | Signed echo feedback |
| `0x8b` | Low nibble sets the delay in 16 ms units |

The sample format and envelope calculations follow the
[BRR block format](https://sneslab.net/wiki/Bit_Rate_Reduction) and
[S-DSP voice registers](https://snes.nesdev.org/wiki/S-DSP_registers).

### Conversion

The writer selects a target definition from each occupied slot. Missing
definitions use a GM program as an intermediate description. An explicit
Sound Canvas melodic program takes priority. Other patches use the name or
a fallback based on envelope and oscillator parameters. The writer emits
a two-operator FM patch, a programmable LA timbre with one active partial
or a Sound Canvas program. Pitched percussion substitutes keep the original
keys. A drum kit spanning many different sounds cannot be represented
faithfully by one FM or LA patch.

The writer preserves empty slots, moves the absolute song and pattern
pointers and copies the original pattern bytes. It parses the finished bank
and checks its device, instrument count and every decoded song. A target
slot beyond the player's limit (64 MT-32 or 100 FM and Sound Canvas slots)
is retained and counted separately.

## Patterns

A pattern starts with a 16-bit body size and a 16-bit row count with flags.
Unpacked rows occupy 128 bytes each, with sixteen eight-byte cells.
Each cell contains four notes, an instrument, a command, a parameter and
a spare byte. Only the song's active channels are read.

For packed rows, flag `0x8000` is set, the low twelve bits give the row
count and a second word gives the width in channels. Each row begins with
a little-endian mask. Read two bits per channel from the most significant
pair downwards, then read the indicated cells in channel order.

| Mask value | Cell |
|---|---|
| 0 | Empty |
| 1 | Command and parameter |
| 2 | Note and instrument |
| 3 | Notes, instrument, command, parameter and optional spare byte |

Flag `0x4000` shortens the four-byte mask to one byte per four channels.
Flag `0x2000` drops the spare byte and `0x1000` reduces full events to a
single note. Command bit 7 selects device-specific behavior. Other
commands use their low five bits for row and continuation processing.

Invalid offsets and truncated records are rejected. Some packed 64-row
patterns end one word early. The parser retains only complete events
within those records and counts affected rows in `Module::incomplete_rows()`.

## Songs before OSL1

With the `convert` feature, the parser recognizes the following three-byte
signatures before checking for OSL1. An import uses a temporary OSL1 bank
in memory. The file stays unchanged.

| Signature | Layout | Voice count byte | Pattern addressing |
|---|---|---|---|
| `B3 9A 01` | RLD B3 | 216 | Fixed 7-byte cells starting at 280 |
| `B4 9A 01` | RLD B4 | 216 | Paragraph table at 280 |
| `B5 9A 01` | RLD B5 | 216 | Paragraph table at 2328 |
| `B6 9A 01` | RLD B6 | 280 | Paragraph table at 2392 |
| `20 AD 01` | ALB | 280 | Paragraph table at 344 plus 16 times the byte at 283 |

The name occupies 20 bytes at offset 3. The 128-byte order list at 24
ends after the last nonzero entry and always includes the first entry.
The next byte after the voice count gives the restart order. The player
falls back to order zero when a shorter edit leaves a stale restart.
Slot presence and volume pairs start at 152. B6 has 64 pairs. Other RLD
variants have 32. ALB uses only the count at 282.

Each paragraph is 16 bytes relative to the table. The entry after the last
used pattern gives the start of instrument data. B4 through B6 use a 16-bit
mask with two bits per channel and at most eight channels per row. ALB
uses one bit per channel and four bytes per present event. The five ALB
percussion lanes follow the melodic tracks. OPL playback uses the ordinary
voice pool for these lanes, so dedicated OPL rhythm mode and historical
pitch slide curves may sound different.

RLD stores a 256-byte record for each occupied slot. A ten-byte name
separates the first eight patch bytes from the remaining parameters.
Roland patch fields identify MT-32 timbres. A second bank can hold 32 FM
editor records of 64 bytes each. ALB has only the editor records. The
importer translates both operators and inverts level and sustain for OPL
attenuation. A blank editor bank leaves the other instrument data active.

Each original pattern has 64 rows. The importer ends the playable rows at
the first D command, translates F to the OSL1 speed command and doubles
the 0–64 volume scale, capped at 127. On a note with no other command,
a slot's default volume is stored as a volume command. When a note also
carries a different effect, that effect takes priority in the single OSL1
command field. The reader retains the order list and reuses shared patterns.
Older files are saved in OSL1 format, including when the output is RLD.

The B3 and B5 layouts are inferred from one B3 file and two B5 files.
Their event sizes, pattern boundaries and instrument banks match those
files. Other revisions remain unverified.
