//! Small bounded reads for Blender thumbnails. Never launch Blender or execute scene scripts.
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub fn preview(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let mut f=std::fs::File::open(path).ok()?;
    let mut magic=[0;4];
    f.read_exact(&mut magic).ok()?;
    f.seek(SeekFrom::Start(0)).ok()?;
    let input=f.take(4<<20);
    match magic {
        [0x28,0xb5,0x2f,0xfd] => {
            let mut d=zstd::stream::read::Decoder::new(input).ok()?;
            d.window_log_max(25).ok()?;
            decode(d)
        }
        [31,139,..] => decode(flate2::read::GzDecoder::new(input)),
        _ => decode(input),
    }
}

fn decode(mut input:impl Read) -> Option<(u32,u32,Vec<u8>)> {
    // One REND block per scene can precede TEST. Read a bounded prefix even
    // for the new 17-byte header, and support a short complete test stream.
    let mut header=Vec::new();
    input.by_ref().take(64<<10).read_to_end(&mut header).ok()?;
    if !header.starts_with(b"BLENDER") { return None }
    let word=|i:usize| u32::from_le_bytes(header[i..i+4].try_into().unwrap());
    for (test,_) in header.windows(4).enumerate().filter(|(_,v)|*v==b"TEST") {
    // Old 32/64-bit BHead and the extended 5.x header have different sizes.
    for offset in [20usize,24,32,28] {
        let pos=test+offset;
        if pos+8>header.len() {continue}
        let (w,h)=(word(pos),word(pos+4));
        if !(1..=1024).contains(&w) || !(1..=1024).contains(&h){continue}
        let bytes=(w*h*4) as usize;
        if ![4,8,12,16,20,24].iter().any(|n| *n<offset && word(test+n) as usize==bytes+8){continue}
        let mut rgba=vec![0;bytes];
        let n=bytes.min(header.len()-pos-8);
        rgba[..n].copy_from_slice(&header[pos+8..pos+8+n]);
        input.read_exact(&mut rgba[n..]).ok()?;
        return Some((w,h,rgba))
    }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn after_a_scene_header() {
        let mut b=[0u8;361];
        b[..17].copy_from_slice(b"BLENDER17-01v0503");
        b[313..317].copy_from_slice(b"TEST");
        b[329..333].copy_from_slice(&16u32.to_le_bytes());
        b[345..353].copy_from_slice(&[1,0,0,0,2,0,0,0]);
        assert_eq!(decode(&b[..]).unwrap().2.len(),8);
        assert!(decode(&b[..360]).is_none());
    }
    #[test]
    fn bounded() {
        let mut b=[0u8;160];
        b[..12].copy_from_slice(b"BLENDER-v400");
        b[12..16].copy_from_slice(b"TEST");
        b[16..20].copy_from_slice(&24u32.to_le_bytes());
        b[36..44].copy_from_slice(&[2,0,0,0,2,0,0,0]);
        assert_eq!(decode(&b[..]).unwrap().2.len(),16);
        b[36..40].fill(255);
        assert!(decode(&b[..]).is_none());
        assert!(decode(&b[..28]).is_none());
    }
}
