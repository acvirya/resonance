//! Seed an isolated native profile; no browser fixture or IPC interception is involved.
use tauri_app_lib::{
    catalogue::{Catalogue, ImportTrack},
    models::Track,
};
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let root = std::path::PathBuf::from(&args[1]);
    assert!(root.is_absolute());
    let count: usize = args.get(2).map(|s| s.parse().unwrap()).unwrap_or(100_000);
    let recommendation = args.get(3).is_some_and(|arg| arg == "--recommendation");
    let seconds = if recommendation {
        let seconds = args.get(4).map_or(12, |arg| arg.parse::<u32>().unwrap());
        assert!(
            (1..=900).contains(&seconds),
            "Invalid analysis fixture length"
        );
        seconds
    } else {
        30
    };
    let db = Catalogue::new(&root.join("music-library")).unwrap();
    for offset in (0..count).step_by(250) {
        db.import((offset..(offset+250).min(count)).map(|i| ImportTrack {
            track: serde_json::from_value::<Track>(serde_json::json!({"id":format!("youtube:{i:011}"),"youtubeId":format!("{i:011}"),"source":"youtube","title":format!("Song {i:05}"),"rawTitle":format!("Song {i:05}"),"musicMetadata":true,"artist":"Benchmark Artist","duration":seconds})).unwrap(),
            library:true, favorite:false, recent:None,
        }).collect()).unwrap();
    }
    let path = root.join("music-library/staging/source.wav");
    let mut wav = Vec::new();
    let bytes = 8000u32 * 2 * seconds;
    wav.extend(b"RIFF");
    wav.extend((36 + bytes).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(8000u32.to_le_bytes());
    wav.extend(16000u32.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(bytes.to_le_bytes());
    wav.resize(44 + bytes as usize, 0);
    for i in 0..count.min(if recommendation { 6 } else { 3 }) {
        if recommendation {
            let frequency = 196. + i as f32 * 9.;
            let (samples, _) = wav[44..].as_chunks_mut::<2>();
            for (sample, bytes) in samples.iter_mut().enumerate() {
                let time = sample as f32 / 8000.;
                let note = time * std::f32::consts::TAU * frequency;
                let value = ((note.sin() + (note * 1.5).sin() * 0.5) * 4500.) as i16;
                *bytes = value.to_le_bytes();
            }
        }
        if recommendation || i == 0 {
            std::fs::write(&path, &wav).unwrap();
        }
        let id = format!("{i:011}");
        db.storage()
            .publish(
                &id,
                &path,
                "wav",
                "audio/wav",
                true,
                db.storage().generation(&id).unwrap().unwrap(),
                None,
            )
            .unwrap();
    }
    if count > 0 {
        std::fs::remove_file(&path).unwrap();
    }
    println!("Seeded {count} tracks in {}", root.display());
}
