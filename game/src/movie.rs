//! The opening: an AVI of JPEG pictures, 15 a second.
use anyhow::{Context, Result, ensure};
use kumite_sdk as sdk;

pub const TEXTURE: u32 = 1;
/// Of the 60 beats a second.
const BEATS: u32 = 4;
/// The `movi` list begins here in the converter's files.
const PICTURES: u64 = 0xdc;

pub struct Movie {
    path: String,
    /// Where each picture is in the file, and its size.
    index: Vec<(u64, u32)>,
    shown: Option<usize>,
}

fn index(list: &[u8]) -> Vec<(u64, u32)> {
    let word = |b: &[u8]| b.iter().rev().fold(0, |v, &b| v << 8 | u32::from(b));
    list.as_chunks::<16>().0.iter().map(|e| (PICTURES + 8 + u64::from(word(&e[8..12])), word(&e[12..]))).collect()
}

impl Movie {
    pub fn open(path: &str) -> Result<Self> {
        let part = |from, len| sdk::file_part(path, from, len).context("The opening is cut short");
        let word = |b: Vec<u8>| Ok::<_, anyhow::Error>(u32::from_le_bytes(b.try_into().ok().context("The opening")?));
        ensure!(part(PICTURES, 4)? == b"movi", "The opening is not the converter's");
        let list = PICTURES + u64::from(word(part(PICTURES - 4, 4)?)?);
        ensure!(part(list, 4)? == b"idx1", "The opening has no index");
        let index = index(&part(list + 8, word(part(list + 4, 4)?)?)?);
        Ok(Self { path: path.into(), index, shown: None })
    }
    pub fn beats(&self) -> u32 {
        self.index.len() as u32 * BEATS
    }
    /// Makes [`TEXTURE`] the picture of a beat.
    pub fn show(&mut self, beat: u32) -> Result<()> {
        let n = (beat / BEATS) as usize;
        if self.shown == Some(n) {
            return Ok(());
        }
        self.shown = Some(n);
        let &(from, len) = self.index.get(n).context("The opening is over")?;
        let data = sdk::file_part(&self.path, from, len).context("The opening is cut short")?;
        let image = image::load_from_memory_with_format(&data, image::ImageFormat::Jpeg)?.into_rgba8();
        ensure!(sdk::texture(TEXTURE, [image.width(), image.height()], true, &image), "Cannot show the opening");
        Ok(())
    }
}

#[test]
fn reads_the_index() {
    let mut e = b"00dc\x10\0\0\0\x04\0\0\0\x34\x12\0\0".to_vec();
    e.extend_from_slice(b"cut");
    assert_eq!(index(&e), [(PICTURES + 12, 0x1234)]);
}
