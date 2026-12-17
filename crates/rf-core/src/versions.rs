//! Group explicit revision suffixes. Bare numbers are often frame numbers.
use std::collections::HashMap;
use crate::Entry;

pub fn revision(name:&str)->Option<(String,u32)>{
    let (stem,ext)=name.rsplit_once('.')?;
    if ext.is_empty(){return None}
    let stem=stem.to_ascii_lowercase();
    let cut=stem.rfind(['_','-',' ','.'])?;
    let suffix=&stem[cut+1..];
    let num=suffix.strip_prefix("version").or_else(||suffix.strip_prefix("rev")).or_else(||suffix.strip_prefix('v'))?;
    if cut==0 || num.is_empty() || num.len()>6 || !num.bytes().all(|x|x.is_ascii_digit()){return None}
    Some((format!("{}.{}",&stem[..cut],ext.to_ascii_lowercase()),num.parse().ok()?))
}

/// Each stack is represented by one actual file. File operations act only on that file.
pub fn stacks(entries:&[Entry],visible:&[u32])->HashMap<u32,Vec<u32>> {
    let mut groups=HashMap::<String,Vec<(u32,u32)>>::new();
    for &i in visible {
        let e=&entries[i as usize];
        if !e.is_dir() && let Some((key,n))=revision(&e.name){
            groups.entry(key).or_default().push((n,i));
        }
    }
    groups.into_values().filter(|v|v.len()>1).map(|mut group|{
        group.sort_by_key(|&(v,i)|std::cmp::Reverse((v,entries[i as usize].modified_ms)));
        (group[0].1,group.into_iter().map(|x|x.1).collect())
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn filenames(){
        assert_eq!(revision("Coast_V12.psd"),revision("coast-rev012.PSD"));
        for f in ["frame_0021.png","post_2026.png","artist.blend1","shot_v1_final.png","v03.jpg"]{
            assert!(revision(f).is_none());
        }
    }
    #[test] fn group(){
        let es:Vec<_>=["a_v2.png","A_v10.png","a_v003.png","a_v03.jpg","frame_002.png"]
          .into_iter().map(|s|Entry::new(s,crate::EntryKind::File,1,0,0,0)).collect();
        let v=stacks(&es,&[0,1,2,3,4]);
        assert_eq!(v.len(),1);
        assert_eq!(v[&1],[1,2,0]);
        assert_eq!(stacks(&es,&[2,3,0])[&2],[2,0]);
    }
}
