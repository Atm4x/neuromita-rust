/// Read a bounded caller-owned RIFF/WAVE file without copying PCM frames.
pub(crate) fn mono_pcm16(wav: &[u8], sample_rate: u32) -> Result<&[u8], &'static str> {
    if wav.len() < 44 || &wav[..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err("expected a RIFF/WAVE file");
    }
    let declared = u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize;
    if declared.checked_add(8) != Some(wav.len()) {
        return Err("invalid RIFF size");
    }
    let mut offset = 12;
    let mut format = false;
    let mut samples = None;
    while offset < wav.len() {
        let header = wav
            .get(offset..offset + 8)
            .ok_or("truncated WAV chunk header")?;
        let size = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        let body = offset + 8;
        let end = body.checked_add(size).ok_or("WAV chunk size overflow")?;
        let chunk = wav.get(body..end).ok_or("truncated WAV chunk")?;
        match &header[..4] {
            b"fmt " if !format && chunk.len() >= 16 => {
                let encoding = u16::from_le_bytes(chunk[..2].try_into().unwrap());
                let channels = u16::from_le_bytes(chunk[2..4].try_into().unwrap());
                let rate = u32::from_le_bytes(chunk[4..8].try_into().unwrap());
                let align = u16::from_le_bytes(chunk[12..14].try_into().unwrap());
                let bits = u16::from_le_bytes(chunk[14..16].try_into().unwrap());
                if (encoding, channels, rate, align, bits) != (1, 1, sample_rate, 2, 16) {
                    return Err("expected mono PCM16 at the required rate");
                }
                format = true;
            }
            b"fmt " => return Err("invalid or duplicate WAV format chunk"),
            b"data" if samples.is_none() && !chunk.is_empty() && chunk.len().is_multiple_of(2) => {
                samples = Some(chunk)
            }
            b"data" => return Err("invalid or duplicate WAV data chunk"),
            _ => {}
        }
        offset = end
            .checked_add(size & 1)
            .filter(|offset| *offset <= wav.len())
            .ok_or("missing WAV chunk padding")?;
    }
    if !format {
        return Err("missing WAV format chunk");
    }
    samples.ok_or("missing WAV data chunk")
}

#[cfg(test)]
mod tests {
    use super::mono_pcm16;

    #[test]
    fn accepts_wav_metadata_before_pcm() {
        let wav = include_bytes!("../../assets/eval/en-01.wav");
        let samples = mono_pcm16(wav, 16_000).unwrap();
        assert_eq!(samples.len(), wav.len() - 78);
        assert!(mono_pcm16(wav, 24_000).is_err());
        assert!(mono_pcm16(&wav[..wav.len() - 1], 16_000).is_err());
    }
}
