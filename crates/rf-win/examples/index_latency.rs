//! Compare cold and warmed filename queries on the same saved index.
//! This example reads only index snapshots and prints aggregate counts and timing.
use rf_win::nameindex::Index;
use std::path::Path;
use std::time::Instant;

fn main() {
    let queries = ["photo", "poster", "final", "project", "screen", "studio", "premiere",
        "archive", "master", "image", "thumb", "design", "shader", "export", "capture",
        "setup", "logo", "work", "texture", "background", "thumbnail", "render", "drawing",
        "design*.png", "*.psd", "app*.exe", "scene ext:blend", "watch", "video", "test"];
    for path in std::env::args_os().skip(1) {
        let ix = Index::load(Path::new(&path)).expect("read index snapshot");
        let memory = ix.memory();
        let mut reference = Vec::new();
        let mut totals = Vec::new();
        let mut warmup = 0;
        for phase in 0..3 {
            if phase == 1 {
                let start = Instant::now();
                ix.warm_search_accel();
                warmup = start.elapsed().as_millis();
            }
            let mut samples = Vec::new();
            for (i, q) in queries.iter().enumerate() {
                if phase < 2 { ix.clear_search_cache(); }
                let start = Instant::now();
                let hits = ix.search(q, None, false, 100).unwrap();
                samples.push(start.elapsed().as_micros());
                if phase == 0 {
                    reference.push(hits);
                } else {
                    assert!(hits == reference[i], "result mismatch at query {i}");
                    let start = Instant::now();
                    let again = ix.search(q, None, false, 100).unwrap();
                    assert!(again == reference[i]);
                    if phase == 2 { samples[i] = start.elapsed().as_micros(); }
                }
            }
            samples.sort_unstable();
            totals.push(samples[samples.len() / 2]);
        }
        println!("entries={} distinct={} queries={} ready={} extra_bytes={} warmup_ms={} median_us [cold, warm, repeated]={:?}",
            ix.len(), ix.distinct_names(), queries.len(), ix.accel_ready(), ix.memory() - memory, warmup, totals);
    }
}
